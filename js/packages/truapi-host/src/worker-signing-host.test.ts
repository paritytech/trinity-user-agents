// A web host booted with `role: "signing"` talks to the same worker script as a
// pairing host, so every message the main thread can send reaches a signing
// runtime too. This drives the real main-thread runtime against the real worker
// script and the signing-enabled testing core, in one process.
import { describe, expect, it, mock } from "bun:test";
import { readFileSync } from "node:fs";

import { asProductId, createClient, createTransport } from "@parity/truapi";
import { bytesToHex, hexToBytes } from "@parity/truapi/scale";
import type { HexString } from "@parity/truapi/scale";

import { createMockHost, mockRuntimeConfig } from "./web/create-mock-host.js";
import { createWebWorkerPairingHostRuntime } from "./web/index.js";
import { DEV_ACCOUNTS } from "./testing/dev-accounts.js";
import { bundledTestStack } from "./test-support.js";
import { wasmIsBuilt } from "./testing/require-wasm.js";

const wasmUrl = new URL(
  "../dist/wasm/testing/truapi_server_bg.wasm",
  import.meta.url,
);
const glueUrl = new URL(
  "../dist/wasm/testing/truapi_server.js",
  import.meta.url,
);
const suite = wasmIsBuilt("testing/truapi_server_bg.wasm")
  ? describe
  : describe.skip;

/** The worker side of a `Worker`, with the worker script running on this thread. */
class InProcessWorker extends EventTarget {
  postMessage(data: unknown): void {
    queueMicrotask(() =>
      globalThis.dispatchEvent(new MessageEvent("message", { data })),
    );
  }
  terminate(): void {}
}

suite("worker serving a signing host", () => {
  // The worker script keeps one runtime per global scope, as a real worker
  // does, so the suite boots it once.
  let booted: ReturnType<typeof boot> | undefined;
  const signingHost = () => (booted ??= boot());

  /** The one person the host lists as a contact, and whom its picker answers with. */
  const CONTACT = `0x${"51".repeat(32)}` as HexString;
  const STRANGER = `0x${"53".repeat(32)}` as HexString;

  async function boot() {
    const glue = await import(glueUrl.href);
    glue.initSync({ module: readFileSync(wasmUrl) });
    mock.module("./wasm/web/truapi_server.js", () => ({
      ...glue,
      default: async () => {},
    }));
    const worker = new InProcessWorker();
    globalThis.postMessage = (data: unknown) =>
      queueMicrotask(() =>
        worker.dispatchEvent(new MessageEvent("message", { data })),
      );
    await import("./worker-runtime.js");

    // A bundled stack rather than `testStack`, so building the runtime reads
    // the stack record through the main thread before the worker is ready.
    const {
      productId: _productId,
      testStack: _testStack,
      ...config
    } = mockRuntimeConfig();
    const hostConfig = { ...config, stack: bundledTestStack() };
    // A product the bundled previewnet stack serves.
    const productId = asProductId("mock.testnet");
    const host = createMockHost();
    const coreStorageReads: string[] = [];
    const { coreStorage } = host.callbacks;
    const runtime = await createWebWorkerPairingHostRuntime(
      worker as unknown as Worker,
      {
        ...host.callbacks,
        coreStorage: {
          ...coreStorage,
          readCoreStorage: (key) => {
            coreStorageReads.push(key.tag);
            return coreStorage.readCoreStorage(key);
          },
        },
        // The browser has blocked every device capability for this origin.
        permissionStatus: { devicePermissionStatus: async () => "Denied" },
        contacts: {
          contacts: async (lookup) => ({
            accounts: lookup.handles.map(() => undefined),
          }),
          pickContact: async () => ({
            tag: "Picked",
            value: { account: CONTACT },
          }),
        },
      },
      { hostConfig: hostConfig as never, role: "signing" },
    );
    const readsBeforeReady = [...coreStorageReads];
    await runtime.activateLocalSession(DEV_ACCOUNTS.alice);
    return { runtime, host, productId, worker, readsBeforeReady };
  }

  it("answers the stack record read before the worker is ready", async () => {
    // The core reads its stored stack while it is built, so the main thread
    // has to serve host calls before `ready`, or `init` waits out its timeout.
    const { readsBeforeReady } = await signingHost();
    expect(readsBeforeReady).toContain("StackRecord");
  });

  it("reads stored permissions through the browser's device gate", async () => {
    // A host mounting a product reads these first to build the iframe `allow`
    // attribute, so a camera the browser blocks must not read as usable.
    const { runtime, productId } = await signingHost();
    const identity = { tag: "IdentityDisclosure" } as const;
    const camera = { tag: "Device", value: "Camera" } as const;
    await runtime.setPermissionAuthorizationStatus(
      productId,
      identity,
      "Authorized",
    );
    await runtime.setPermissionAuthorizationStatus(
      productId,
      camera,
      "Authorized",
    );
    expect(
      await runtime.getPermissionAuthorizationStatuses(productId, [
        identity,
        camera,
      ]),
    ).toEqual(["Authorized", "Denied"]);
  });

  it("hands a Worker product's chat calls to the host", async () => {
    const { runtime, host, productId } = await signingHost();
    const provider = await runtime.createProvider({
      productId,
      executionKind: "Worker",
    });
    try {
      const client = createClient(createTransport(provider));
      const created = await client.chat.createRoom({
        roomIdSource: "lobby",
        name: "Lobby",
        icon: "",
        config: {
          productSource: false,
          reactionDetails: false,
          reportSeen: false,
        },
      });
      const { status, roomId } = created._unsafeUnwrap();
      expect(status).toBe("New");
      // The core makes the id, and the host stores the room under it.
      expect(roomId).toMatch(/^0x[0-9a-f]{64}$/);
      expect(host.getChatRooms()).toEqual([
        { roomId, participatingAs: "RoomHost" },
      ]);
    } finally {
      provider.dispose();
    }
  });

  it("refuses a pairing-only request by name", async () => {
    const { runtime } = await signingHost();
    await expect(runtime.getSessionChatIdentityKey()).rejects.toThrow(
      "getSessionChatIdentityKey needs a pairing host; this runtime is a signing host",
    );
  });

  it("mints the handles contacts.pick gives a product, per product and session", async () => {
    const { runtime, productId } = await signingHost();
    const provider = await runtime.createProvider({ productId });
    try {
      const client = createClient(createTransport(provider));
      const outcome = (await client.contacts.pick({}))._unsafeUnwrap().outcome;
      if (outcome.tag !== "Picked") throw new Error(`picked ${outcome.tag}`);
      const asAlice = await runtime.contactHandles(productId, [
        hexToBytes(STRANGER),
        hexToBytes(CONTACT),
      ]);
      expect(asAlice?.map(bytesToHex)[1]).toBe(outcome.value.handle.bytes);
      expect(bytesToHex(asAlice![0])).not.toBe(outcome.value.handle.bytes);

      // Another product knows the same person by another handle.
      const elsewhere = await runtime.contactHandles("other.testnet", [
        hexToBytes(CONTACT),
      ]);
      expect(bytesToHex(elsewhere![0])).not.toBe(outcome.value.handle.bytes);

      // Another session keys another user's handles: an answer minted under
      // one must never be taken for the next.
      await runtime.activateLocalSession(DEV_ACCOUNTS.bob);
      const asBob = await runtime.contactHandles(productId, [
        hexToBytes(CONTACT),
      ]);
      expect(bytesToHex(asBob![0])).not.toBe(outcome.value.handle.bytes);
    } finally {
      provider.dispose();
      await runtime.activateLocalSession(DEV_ACCOUNTS.alice);
    }
  });

  it("refuses packed accounts that are not whole in the core itself", async () => {
    const { worker } = await signingHost();
    const answer = new Promise<unknown>((resolve) =>
      worker.addEventListener("message", (event) => {
        const data = (event as MessageEvent).data as {
          kind: string;
          requestId?: number;
        };
        if (data.kind === "contactHandlesResponse" && data.requestId === -1)
          resolve(data);
      }),
    );
    globalThis.dispatchEvent(
      new MessageEvent("message", {
        data: {
          kind: "contactHandles",
          requestId: -1,
          productId: "mock.testnet",
          accounts: new Uint8Array(33),
        },
      }),
    );
    expect(await answer).toEqual({
      kind: "contactHandlesResponse",
      requestId: -1,
      ok: false,
      error: "contact accounts are 32 bytes each, got 33 bytes",
    });
  });

  it("refuses a notification account that is not 32 bytes in the core itself", async () => {
    const { worker } = await signingHost();
    const answer = new Promise<unknown>((resolve) =>
      worker.addEventListener("message", (event) => {
        const data = (event as MessageEvent).data as {
          kind: string;
          requestId?: number;
        };
        if (
          data.kind === "claimNotificationAccountResponse" &&
          data.requestId === -2
        )
          resolve(data);
      }),
    );
    globalThis.dispatchEvent(
      new MessageEvent("message", {
        data: {
          kind: "claimNotificationAccount",
          requestId: -2,
          target: new Uint8Array(31),
          submit: false,
        },
      }),
    );
    expect(await answer).toEqual({
      kind: "claimNotificationAccountResponse",
      requestId: -2,
      ok: false,
      error: "a notification account is 32 bytes",
    });
  });

  it("refuses a product account index that is not 32 bytes in the core itself", async () => {
    const { worker } = await signingHost();
    const answer = new Promise<unknown>((resolve) =>
      worker.addEventListener("message", (event) => {
        const data = (event as MessageEvent).data as {
          kind: string;
          requestId?: number;
        };
        if (
          data.kind === "claimProductStatementAccountResponse" &&
          data.requestId === -3
        )
          resolve(data);
      }),
    );
    globalThis.dispatchEvent(
      new MessageEvent("message", {
        data: {
          kind: "claimProductStatementAccount",
          requestId: -3,
          productId: "contact-chat.paseo",
          index: new Uint8Array(33),
          submit: false,
        },
      }),
    );
    expect(await answer).toEqual({
      kind: "claimProductStatementAccountResponse",
      requestId: -3,
      ok: false,
      error: "a product account index is 32 bytes",
    });
  });
  it("answers the host's backup account, and its signature over a backup pointer only", async () => {
    const { runtime } = await signingHost();
    const account = await runtime.backupAccount();
    // A pointer statement's unsigned signing payload: an expiry a day ahead,
    // a channel, one topic, and data the size of a sealed pointer.
    const data = new Uint8Array([
      ...new TextEncoder().encode("twhb/ptr/1"),
      ...new Uint8Array(54).fill(0x5e),
    ]);
    const lapses = BigInt(Math.floor(Date.now() / 1000) + 86_400);
    const pointer = new Uint8Array([
      0x02,
      ...new Uint8Array(new BigUint64Array([lapses << 32n]).buffer),
      0x03,
      ...new Uint8Array(32).fill(0x11),
      0x04,
      ...new Uint8Array(32).fill(0x22),
      0x08,
      ...new Uint8Array(new Uint16Array([(data.length << 2) | 1]).buffer),
      ...data,
    ]);

    expect(account.length).toBe(32);
    expect(await runtime.backupAccount()).toEqual(account);
    expect((await runtime.signBackupPointer(pointer)).length).toBe(64);
    await expect(
      runtime.signBackupPointer(
        new TextEncoder().encode("transfer everything"),
      ),
    ).rejects.toThrow("not a backup pointer");
  });
});
