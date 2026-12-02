// A web host booted with `role: "signing"` talks to the same worker script as a
// pairing host, so every message the main thread can send reaches a signing
// runtime too. This drives the real main-thread runtime against the real worker
// script and the signing-enabled testing core, in one process.
import { describe, expect, it, mock } from "bun:test";
import { readFileSync } from "node:fs";

import { asProductId, createClient, createTransport } from "@parity/truapi";

import type { WorkerAttempt, WorkerExecution, WorkerHost } from "./runtime.js";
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
    const workerStart = Promise.withResolvers<{
      attempt: WorkerAttempt;
      host: WorkerHost;
    }>();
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
      },
      {
        hostConfig: hostConfig as never,
        role: "signing",
        workerEngine: {
          start: (_, attempt, host) => workerStart.resolve({ attempt, host }),
          stop() {},
        },
      },
    );
    const readsBeforeReady = [...coreStorageReads];
    await runtime.activateLocalSession(DEV_ACCOUNTS.alice);
    return { runtime, host, productId, readsBeforeReady, workerStart };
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

  it("connects the worker to host Chat and buffers actions until the worker subscribes", async () => {
    const { runtime, host, productId, workerStart } = await signingHost();
    const running = Promise.withResolvers<WorkerExecution>();
    const unobserve = runtime.observeWorker(productId, (state) => {
      if (state.state === "running") running.resolve(state.execution);
    });
    const claim = runtime.claimWorker(productId);
    try {
      const { attempt, host: issuingHost } = await workerStart.promise;
      const provider = await issuingHost.openWorkerExecution(attempt);
      const client = createClient(createTransport(provider));
      attempt.moduleStarted();
      (await client.system.handshake())._unsafeUnwrap();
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
      const action = {
        roomId,
        peer: "alice",
        payload: {
          tag: "ActionTriggered",
          value: { messageId: "message", actionId: "confirm" },
        },
      } as const;
      await (await running.promise).publishChatAction(action);
      const received = Promise.withResolvers<unknown>();
      const subscription = client.chat.actionSubscribe().subscribe({
        next: received.resolve,
        error: received.reject,
      });
      try {
        expect(await received.promise).toEqual(action);
      } finally {
        subscription.unsubscribe();
      }
    } finally {
      unobserve();
      claim.release();
    }
  });

  it("refuses a pairing-only request by name", async () => {
    const { runtime } = await signingHost();
    await expect(runtime.getSessionChatIdentityKey()).rejects.toThrow(
      "getSessionChatIdentityKey needs a pairing host; this runtime is a signing host",
    );
  });
});
