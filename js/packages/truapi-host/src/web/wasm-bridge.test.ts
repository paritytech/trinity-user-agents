import {
  asProductId,
  createClient,
  createMessagePortProvider,
  createTransport,
} from "@parity/truapi";
import { describe, expect, it } from "bun:test";
import { readFileSync } from "node:fs";

import {
  CoreStorageKey,
  type JsonRpcConnection,
} from "../generated/host-callbacks.js";
import { createMockHost, mockRuntimeConfig } from "./create-mock-host.js";
import type {
  BundledStack,
  StackCallbacks,
  StackFetchAnswer,
  StackFetchRequest,
  StackImportError,
  StackStatus,
} from "../runtime.js";
import { bundledTestStack } from "../test-support.js";
import { wasmIsBuilt } from "../testing/require-wasm.js";

/**
 * {@link mockRuntimeConfig} with the bundled previewnet stack in place of its
 * test stack: the production bundle reads only a `stack`. The product
 * is one previewnet serves.
 */
function bundledRuntimeConfig() {
  const { testStack: _testStack, ...config } = mockRuntimeConfig();
  return {
    ...config,
    productId: asProductId("mock.testnet"),
    stack: bundledTestStack(),
  };
}

/** `stack` with its build config as `edit` leaves it. */
function withConfig(
  stack: BundledStack,
  edit: (config: Record<string, unknown>) => void,
): BundledStack {
  const config = JSON.parse(new TextDecoder().decode(stack.config));
  edit(config);
  return { ...stack, config: new TextEncoder().encode(JSON.stringify(config)) };
}

/**
 * A connection to a node that gives `genesisHash` as its chain's, as one whose
 * chain restarted from genesis does. It answers no other request.
 */
function chainWithGenesis(genesisHash: string): JsonRpcConnection {
  const answers: string[] = [];
  let closed = false;
  let wake = () => {};
  return {
    send(request) {
      const { id, method } = JSON.parse(request);
      if (method !== "chainSpec_v1_genesisHash") return;
      answers.push(JSON.stringify({ jsonrpc: "2.0", id, result: genesisHash }));
      wake();
    },
    async *responses() {
      while (!closed) {
        // Waits only with nothing to deliver, so no answer or close that
        // comes while one is being delivered is missed.
        if (answers.length === 0) {
          await new Promise<void>((resolve) => (wake = resolve));
        }
        yield* answers.splice(0);
      }
    },
    close() {
      closed = true;
      wake();
    },
  };
}

// Drives the REAL truapi WASM core against createMockHost's callbacks —
// headless, no browser, no worker — to prove the JS↔SCALE↔WASM callback bridge.
// Requires the built WASM artifact (`npm run build:wasm`); skipped when it is
// absent so a plain `bun test` on a fresh checkout stays green.
//
// The `host-wasm` CI job builds both bundles and sets `REQUIRE_WASM=1`, so a
// missing artefact fails that run loudly rather than skipping green. `ts-host`
// does not build the WASM, so this suite skips there, which is why the two jobs
// are separate.
const wasmUrl = new URL(
  "../../dist/wasm/web/truapi_server_bg.wasm",
  import.meta.url,
);
const glueUrl = new URL(
  "../../dist/wasm/web/truapi_server.js",
  import.meta.url,
);
/** Starts a pairing host on a stack, as the production bundle does. */
async function pairingHostStarter(): Promise<
  (stack: BundledStack) => Promise<unknown>
> {
  const { initSync, WasmPairingHostRuntime } = await import(glueUrl.href);
  const { createWasmRawCallbacks } =
    await import("../generated/host-callbacks-adapter.js");
  initSync({ module: readFileSync(wasmUrl) });
  const { productId: _productId, ...hostConfig } = bundledRuntimeConfig();
  return (stack) =>
    WasmPairingHostRuntime.create(
      {
        ...createWasmRawCallbacks(createMockHost().callbacks),
        startWorker: () => ({ stop() {} }),
      },
      { ...hostConfig, stack },
    );
}

// The gate lives in `require-wasm.ts` so rewriting any one suite cannot
// quietly disable it for the others.
const suite = wasmIsBuilt("web/truapi_server_bg.wasm")
  ? describe
  : describe.skip;

suite("real WASM core ↔ createMockHost bridge", () => {
  it.skipIf(!wasmIsBuilt("testing/truapi_server_bg.wasm"))(
    "uses the Rust lifecycle for module, transport and late failure reports",
    async () => {
      const { createWasmRawCallbacks } =
        await import("../generated/host-callbacks-adapter.js");
      const { productId, ...config } = bundledRuntimeConfig();
      for (const [bundle, hostRole] of [
        ["web", "WasmPairingHostRuntime"],
        ["testing", "WasmSigningHostRuntime"],
      ] as const) {
        const glue = new URL(
          `../../dist/wasm/${bundle}/truapi_server.js`,
          import.meta.url,
        );
        const binary = new URL(
          `../../dist/wasm/${bundle}/truapi_server_bg.wasm`,
          import.meta.url,
        );
        const module = await import(glue.href);
        module.initSync({ module: readFileSync(binary) });
        const Host = module[hostRole];
        type Attempt = InstanceType<typeof module.WorkerAttempt>;
        type Execution = InstanceType<typeof module.WasmWorkerExecution>;
        const starts: Attempt[] = [];
        const stops: bigint[] = [];
        const callbacks = {
          ...createWasmRawCallbacks(createMockHost().callbacks),
          startWorker(attempt: Attempt) {
            expect(attempt.productId).toBe(productId);
            starts.push(attempt);
            return {
              id: attempt.id,
              stop() {
                stops.push(this.id);
              },
            };
          },
        };
        const host = await Host.create(callbacks, config);
        const states: unknown[] = [];
        const finished = Promise.withResolvers<void>();
        const observer = host.observeWorker(
          productId,
          (name: string, execution?: Execution) => {
            states.push(execution === undefined ? name : [name, execution.id]);
            execution?.free();
            if (name === "finished") finished.resolve();
          },
        );
        const claim = host.claimWorker(productId);
        const released = host.claimWorker(productId);
        const waiting = Promise.withResolvers<string>();
        const wait = released.waitForExecution(waiting.resolve);
        released.free();
        expect(await waiting.promise).toBe("finished");
        wait.free();
        const first = starts[0]!;
        function connect(attempt: Attempt) {
          const channel = new MessageChannel();
          const core = attempt.openExecution({
            emitFrame: (frame: Uint8Array) => channel.port1.postMessage(frame),
          });
          channel.port1.onmessage = (event: MessageEvent) =>
            void core.receiveFrame(event.data);
          const provider = createMessagePortProvider(channel.port2);
          return {
            handshake: () =>
              createClient(createTransport(provider)).system.handshake(),
            close() {
              channel.port1.close();
              channel.port2.close();
              core.free();
            },
          };
        }
        const other = await Host.create(callbacks, config);
        const otherClaim = other.claimWorker(productId);
        const otherAttempt = starts.pop()!;
        expect(first).toBeInstanceOf(module.WorkerAttempt);
        expect(otherAttempt.id).toBe(first.id);
        const original = connect(first);
        const concurrent = connect(otherAttempt);
        (await original.handshake())._unsafeUnwrap();
        expect(first.moduleStarted()).toBe(true);
        expect(first.failed("module exited")).toBe(true);
        const second = starts[1]!;
        expect(second.id).toBeGreaterThan(first.id);
        expect(first.failed("late exit")).toBe(false);
        expect(() => first.openExecution({ emitFrame() {} })).toThrow(/closed/);
        const replacement = connect(second);
        expect(second.moduleStarted()).toBe(true);
        (await replacement.handshake())._unsafeUnwrap();
        claim.free();
        await new Promise((resolve) => setTimeout(resolve, 0));
        expect(stops).toEqual([first.id, second.id]);
        expect(states).toEqual([
          "idle",
          "pending",
          ["running", first.id],
          "pending",
          ["running", second.id],
          "idle",
        ]);
        otherClaim.free();
        other.free();
        expect(() => otherAttempt.openExecution({ emitFrame() {} })).toThrow(
          /closed/,
        );
        otherAttempt.free();
        concurrent.close();
        original.close();
        replacement.close();
        first.free();
        second.free();
        host.free();
        await finished.promise;
        expect(states.at(-1)).toBe("finished");
        observer.free();
      }
    },
  );

  it("constructs normalized product IDs through the existing Rust core", async () => {
    const { initSync, parseProductId } = await import(glueUrl.href);
    initSync({ module: readFileSync(wasmUrl) });
    expect([
      parseProductId(" PEOPL.DOT "),
      parseProductId("localhost:3000"),
      parseProductId("worker.truapi-playground.paseo"),
    ]).toEqual([
      "peopl.dot",
      "localhost:3000",
      "worker.truapi-playground.paseo",
    ]);
    expect(() => parseProductId("not a product")).toThrow();
  });

  it("opens a product only under an id the stack serves, and names that id", async () => {
    const { WasmPairingHostRuntime, initSync } = await import(glueUrl.href);
    const { createWasmRawCallbacks } =
      await import("../generated/host-callbacks-adapter.js");
    initSync({ module: readFileSync(wasmUrl) });
    const { productId: _productId, ...hostConfig } = bundledRuntimeConfig();
    const runtime = await WasmPairingHostRuntime.create(
      {
        ...createWasmRawCallbacks(createMockHost().callbacks),
        startWorker: () => ({ stop() {} }),
      },
      hostConfig,
    );
    const open = (productId: string) =>
      runtime.productRuntime({ productId }, { emitFrame: () => {} });

    // The bundled stack is previewnet, on `testnet`. A name under `dot` is
    // that stack's own product, which the host asks for before it opens it,
    // so the host and the core hold one id for it.
    expect([
      runtime.parseProductId(" Game.DOT "),
      runtime.parseProductId("game.testnet"),
      runtime.parseProductId("localhost:3000"),
    ]).toEqual(["game.testnet", "game.testnet", "localhost:3000"]);
    expect(() => runtime.parseProductId("game.paseo")).toThrow(
      "the testnet stack serves no product under the id game.paseo",
    );
    expect(() => open("game.dot")).toThrow(
      "the testnet stack serves no product under the id game.dot, which names its product game.testnet",
    );
    expect(() => open("game.paseo")).toThrow(
      "the testnet stack serves no product under the id game.paseo",
    );
    open("game.testnet").dispose();
  });

  it("distinguishes product IDs from shared labels in persisted storage keys", async () => {
    const { initSync, describeCoreStorageKey } = await import(glueUrl.href);
    initSync({ module: readFileSync(wasmUrl) });
    const keys: CoreStorageKey[] = [
      { tag: "ProductManifest", value: { productLabel: "peopl" } },
      { tag: "AutoSigningKey", value: { productId: asProductId("peopl.dot") } },
      {
        tag: "PermissionAuthorization",
        value: {
          scope: "caller",
          request: {
            tag: "CrossProductSignature",
            value: { target: "target", kind: "Raw" },
          },
        },
      },
    ];
    expect(
      keys.map((key) => describeCoreStorageKey(CoreStorageKey.enc(key))),
    ).toEqual([
      { kind: "ProductManifest", productLabel: "peopl" },
      { kind: "AutoSigningKey", productId: "peopl.dot" },
      { kind: "PermissionAuthorization", productLabel: "caller" },
    ]);
  });

  it("the core invokes createMockHost callbacks across the JS↔SCALE↔WASM boundary", async () => {
    const { initSync, WasmPairingHostRuntime } = await import(glueUrl.href);
    const { createWasmRawCallbacks } =
      await import("../generated/host-callbacks-adapter.js");
    initSync({ module: readFileSync(wasmUrl) });

    const mock = createMockHost();
    const invoked: string[] = [];
    const coreStorage = mock.callbacks.coreStorage;
    const readCoreStorage = coreStorage.readCoreStorage.bind(coreStorage);
    coreStorage.readCoreStorage = async (key) => {
      invoked.push(`readCoreStorage:${key.tag}`);
      return readCoreStorage(key);
    };

    const raw = {
      ...createWasmRawCallbacks(mock.callbacks),
      startWorker: () => ({ stop() {} }),
    };
    const { productId, ...hostConfig } = bundledRuntimeConfig();
    const runtime = await WasmPairingHostRuntime.create(raw, hostConfig);
    // The core emits response frames through `emitFrame`; the worker supplies
    // it per-core outside the generated adapter, so the harness does too.
    runtime.productRuntime({ productId }, { emitFrame: () => {} });
    // The real core reads its auth session on startup, which crosses the bridge
    // into the mock's readCoreStorage with a SCALE-decoded CoreStorageKey.
    await new Promise((resolve) => setTimeout(resolve, 200));

    // Building the runtime also reads the stack record, so the auth session
    // read is named: it is the one that proves the startup traffic crossed.
    expect(invoked).toContain("readCoreStorage:AuthSession");

    // The same traffic must be visible through the control surface, because
    // that count is what a harness waits on to decide the wire is live.
    expect(mock.getHostCallCount()).toBeGreaterThan(
      invoked.filter((call) => call === "readCoreStorage:StackRecord").length,
    );
  });

  it("takes a stack link without a key only without reserved values", async () => {
    // A testnet or dev build may ship an unsigned stack, such as a local
    // previewnet-engine network. A build allowed reserved values pins its
    // stack to copies signed with the key in the config's link, so the
    // production bundle refuses a link without one there.
    const start = await pairingHostStarter();
    const keyless = (allowed: boolean) =>
      withConfig(bundledTestStack(), (config) => {
        const link = new URL(String(config.link));
        link.searchParams.delete("key");
        config.link = link.href;
        config.reservedValues = { allowed };
      });

    await expect(start(keyless(false))).resolves.toBeDefined();
    await expect(start(keyless(true))).rejects.toThrow(
      "runtimeConfig.stack: stack pointer has no key",
    );
  });

  it("holds a stack to the reserved values its build adds", async () => {
    // A build that reserves previewnet's TLD or one of its genesis hashes
    // does not start previewnet, and one that allows its stack every reserved
    // value has none of its own to add.
    const start = await pairingHostStarter();
    const stack = bundledTestStack();
    const envelope = JSON.parse(new TextDecoder().decode(stack.descriptor));
    const genesisHash: string = JSON.parse(atob(envelope.payload)).chains[0]
      .genesisHash;
    const reserving = (reservedValues: object) =>
      start(
        withConfig(stack, (config) => (config.reservedValues = reservedValues)),
      );

    await expect(
      reserving({ allowed: false, extraTlds: ["testnet"] }),
    ).rejects.toThrow(
      "runtimeConfig.stack: stack uses the reserved tld testnet",
    );
    await expect(
      reserving({ allowed: false, extraGenesisHashes: [genesisHash] }),
    ).rejects.toThrow(
      `runtimeConfig.stack: stack uses the reserved genesis hash ${genesisHash}`,
    );
    await expect(
      reserving({ allowed: true, extraTlds: ["testnet"] }),
    ).rejects.toThrow(
      "runtimeConfig.stack: reserved values that allow the stack every reserved value cannot reserve extra ones",
    );
    await expect(reserving({ allowed: true })).resolves.toBeDefined();
  });

  it("refuses a stack field it does not have", async () => {
    // A host still passing the link and policy itself would have them read as
    // absent, and would meet a refusal that does not name its mistake.
    const start = await pairingHostStarter();
    const { config: _config, ...stack } = bundledTestStack();

    await expect(
      start({
        ...stack,
        pointer: "polkadotapp://stack",
      } as unknown as BundledStack),
    ).rejects.toThrow(
      "runtimeConfig.stack.pointer is not a field; runtimeConfig.stack takes config, descriptor, imported",
    );
  });

  it("refuses a build config it cannot read", async () => {
    // The config is the build's whole choice of stack and policy, so the core
    // starts nothing from one that is not bytes or not in the format.
    const start = await pairingHostStarter();
    const stack = bundledTestStack();
    const refusal = async (attempt: BundledStack) => {
      try {
        await start(attempt);
        return "started";
      } catch (error) {
        return String(error);
      }
    };

    expect(
      await Promise.all(
        [
          {
            ...stack,
            config: new TextDecoder().decode(stack.config),
          } as unknown as BundledStack,
          withConfig(stack, (config) => (config.$v = 2)),
          withConfig(stack, (config) => (config.reservedValues = {})),
        ].map(refusal),
      ),
    ).toEqual([
      "runtimeConfig.stack.config must be a Uint8Array",
      "runtimeConfig.stack.config: build config $v is 2; this core reads 1",
      expect.stringContaining(
        "runtimeConfig.stack.config: build config is malformed: missing field `allowed`",
      ),
    ]);
  });

  it("imports a stack only once and only where the build accepts it", async () => {
    // A runtime that fetched a stack on first use would run it before the
    // person confirmed it. The import is a step of its own: it stores the
    // first copy and gives the prompt's facts, and a runtime on that link
    // only opens what was stored. A link to the build's own stack is no
    // import, and a build that does not accept imports refuses the rest.
    const { initSync, WasmPairingHostRuntime, importStack } = await import(
      glueUrl.href
    );
    const { createWasmRawCallbacks } =
      await import("../generated/host-callbacks-adapter.js");
    initSync({ module: readFileSync(wasmUrl) });
    const { productId: _productId, ...hostConfig } = bundledRuntimeConfig();
    const stacks = new URL("../../../../../stacks/", import.meta.url);
    const paseo = readFileSync(new URL("paseo-next-v2.json", stacks));
    const paseoLink = readFileSync(new URL("paseo-next-v2.link", stacks))
      .toString("utf8")
      .trim();
    const ownLink = JSON.parse(
      new TextDecoder().decode(hostConfig.stack.config),
    ).link;
    const paseoUrl = new URL(paseoLink).searchParams.get("url");
    const fetched: string[] = [];
    const mock = createMockHost();
    const callbacks = {
      ...createWasmRawCallbacks(mock.callbacks),
      startWorker: () => ({ stop() {} }),
      fetchStackDescriptor: async (asked: StackFetchRequest) => {
        // The runtime also asks the stack's DUB through this callback.
        if (asked.url !== paseoUrl) throw new Error("no DUB here");
        fetched.push(asked.url);
        return { status: 200, body: new Uint8Array(paseo) };
      },
    };
    const outcome = (attempt: Promise<unknown>) =>
      attempt.then(
        (value) => value,
        (error) => String(error),
      );
    const imported = { ...hostConfig.stack, imported: paseoLink };
    const release = withConfig(imported, (config) => delete config.imports);

    const beforeTheImport = await outcome(
      WasmPairingHostRuntime.create(callbacks, {
        ...hostConfig,
        stack: imported,
      }),
    );
    const outcomes = [
      await outcome(
        importStack(callbacks, { ...hostConfig.stack, imported: ownLink }),
      ),
      await outcome(importStack(callbacks, release)),
      await outcome(importStack(callbacks, imported)),
    ];
    const runtime = await WasmPairingHostRuntime.create(callbacks, {
      ...hostConfig,
      stack: imported,
    });

    try {
      expect([beforeTheImport, outcomes, fetched.length]).toEqual([
        "runtimeConfig.stack: the imported stack has no stored copy the core can run; import it first",
        [
          { kind: "bundled" },
          "Error: importStack: this build does not accept imported stacks",
          {
            kind: "imported",
            prompt: {
              name: "Paseo Next v2",
              unsigned: false,
              localUnencrypted: false,
              sharesBundledTld: false,
            },
          },
        ],
        1,
      ]);
      expect(JSON.parse(runtime.stackStatus().descriptor).id).toBe(
        "paseo-next-v2",
      );
    } finally {
      runtime.free();
    }
  });

  it("rejects each refused import with the kind of refusal", async () => {
    // A host tells the person what to do from why the import failed: fix the
    // link, try later, or pick another stack. It reads that from `kind`, never
    // from the message.
    const { initSync, importStack } = await import(glueUrl.href);
    const { createWasmRawCallbacks } =
      await import("../generated/host-callbacks-adapter.js");
    initSync({ module: readFileSync(wasmUrl) });
    const { productId: _productId, ...hostConfig } = bundledRuntimeConfig();
    const stacks = new URL("../../../../../stacks/", import.meta.url);
    const paseoLink = readFileSync(new URL("paseo-next-v2.link", stacks))
      .toString("utf8")
      .trim();
    const signed = JSON.parse(
      readFileSync(new URL("paseo-next-v2.json", stacks)).toString("utf8"),
    );
    const runnable = JSON.parse(
      Buffer.from(signed.payload, "base64").toString("utf8"),
    );
    const expired = { ...runnable, expiresAt: 1 };
    const runnableUrl = "https://unsigned.test.invalid/runnable.json";
    const unsignedLink = (url: string) => {
      const link = new URL(paseoLink);
      link.searchParams.delete("key");
      link.searchParams.set("url", url);
      return link.href;
    };
    const served: Record<string, unknown> = {
      [runnableUrl]: runnable,
      "https://unsigned.test.invalid/expired.json": expired,
      "https://unsigned.test.invalid/broken.json": {},
    };
    const callbacks = {
      ...createWasmRawCallbacks(createMockHost().callbacks),
      startWorker: () => ({ stop() {} }),
      fetchStackDescriptor: async (asked: StackFetchRequest) => {
        const descriptor = served[asked.url];
        if (descriptor === undefined) throw new Error("connection refused");
        const body = new TextEncoder().encode(JSON.stringify(descriptor));
        return { status: 200, body };
      },
    };
    const kindOf = (stack: BundledStack, replaced = {}) =>
      importStack({ ...callbacks, ...replaced }, stack).then(
        () => "imported",
        (error: StackImportError) => [error.kind, error.message.split(":")[0]],
      );
    const failing = async () => {
      throw new Error("storage failed");
    };
    const importing = (imported: string) => ({
      ...hostConfig.stack,
      imported,
    });
    const release = withConfig(importing(paseoLink), (config) => {
      delete config.imports;
    });

    expect(
      await Promise.all([
        kindOf({ ...importing(paseoLink), descriptor: new Uint8Array() }),
        // The host passed no fetch, so trying again later cannot help.
        kindOf(importing(unsignedLink(runnableUrl)), {
          fetchStackDescriptor: undefined,
        }),
        kindOf(importing("not a link")),
        kindOf(release),
        kindOf(
          importing(unsignedLink("https://unsigned.test.invalid/down.json")),
        ),
        kindOf(
          importing(unsignedLink("https://unsigned.test.invalid/broken.json")),
        ),
        kindOf(
          importing(unsignedLink("https://unsigned.test.invalid/expired.json")),
        ),
        kindOf(importing(unsignedLink(runnableUrl)), {
          writeCoreStorage: failing,
        }),
        kindOf(importing(unsignedLink(runnableUrl)), {
          readCoreStorage: failing,
        }),
      ]),
    ).toEqual([
      ["invalid", "importStack"],
      ["invalid", "importStack"],
      ["invalidLink", "importStack"],
      ["importsNotAccepted", "importStack"],
      ["unreachable", "importStack"],
      ["refused", "importStack"],
      ["expired", "importStack"],
      ["notStored", "importStack"],
      ["storageUnavailable", "importStack"],
    ]);
  });

  it("refreshes the stack through the host's fetch and reports each change", async () => {
    // The published descriptor moves when a stack restarts its chains. The
    // core has no HTTP client, so a web host follows it only if the request,
    // the answer, the status and the record all cross the bridge intact.
    const { initSync, WasmPairingHostRuntime } = await import(glueUrl.href);
    const { createWasmRawCallbacks } =
      await import("../generated/host-callbacks-adapter.js");
    initSync({ module: readFileSync(wasmUrl) });
    const { productId: _productId, ...hostConfig } = bundledRuntimeConfig();
    const { link } = JSON.parse(
      new TextDecoder().decode(hostConfig.stack.config),
    );
    const request = {
      url: new URL(link).searchParams.get("url"),
      maxBytes: 1024 * 1024,
    };
    const requests: StackFetchRequest[] = [];
    const statuses: StackStatus[] = [];
    // The first answer is a redirect. The host passes it on as it came, and
    // the core refuses it.
    const mirror = "https://mirror.example/trinity-stack.json";
    const answers: StackFetchAnswer[] = [
      { status: 302, location: mirror },
      { status: 200, body: hostConfig.stack.descriptor, etag: '"v1"' },
    ];
    let online = false;
    const stackCallbacks: StackCallbacks = {
      fetchStackDescriptor: async (asked) => {
        // The core asks for the DUB's attester here too, and this test fails it.
        if (asked.url !== request.url) throw new Error("no DUB here");
        requests.push(asked);
        const answer = online ? answers.shift() : undefined;
        if (!answer) throw new Error("offline");
        return answer;
      },
      stackChanged: (status) => statuses.push(status),
    };
    const settled = () => new Promise((resolve) => setTimeout(resolve, 200));
    // One host, so the core storage the first runtime writes is what the
    // second one reads.
    const mock = createMockHost();
    const start = () =>
      WasmPairingHostRuntime.create(
        {
          ...createWasmRawCallbacks(mock.callbacks),
          startWorker: () => ({ stop() {} }),
          ...stackCallbacks,
        },
        hostConfig,
      );

    const runtime = await start();
    await settled();
    online = true;
    runtime.refreshStack();
    await settled();
    runtime.refreshStack();
    await settled();

    expect(requests).toEqual([request, request, request]);
    expect(statuses.map((status) => status.lastRefresh)).toEqual([
      undefined,
      { outcome: "unreachable", reason: "offline" },
      {
        outcome: "unreachable",
        reason: `HTTP 302 to ${mirror}; redirects are not followed`,
      },
      { outcome: "current" },
    ]);
    expect(runtime.stackStatus()).toEqual(statuses[3]);
    const descriptor = JSON.parse(statuses[3].descriptor);
    expect([descriptor.id, statuses[3].generation]).toEqual([
      "previewnet",
      descriptor.generation,
    ]);

    // The record went to core storage. A core built from the bundled copy
    // alone would fetch at once; one that read the record knows its copy was
    // fetched moments ago and waits for the hour.
    const restarted = await start();
    await settled();
    expect([requests.length, restarted.stackStatus().descriptor]).toEqual([
      3,
      statuses[3].descriptor,
    ]);
  });

  it("tells a host without fetchStackDescriptor the status at start", async () => {
    // stackChanged is documented to report the status at start. A host that
    // does not fetch the descriptor still shows which stack it runs.
    const { initSync, WasmPairingHostRuntime } = await import(glueUrl.href);
    const { createWasmRawCallbacks } =
      await import("../generated/host-callbacks-adapter.js");
    initSync({ module: readFileSync(wasmUrl) });
    const { productId: _productId, ...hostConfig } = bundledRuntimeConfig();
    const statuses: StackStatus[] = [];

    const runtime = await WasmPairingHostRuntime.create(
      {
        ...createWasmRawCallbacks(createMockHost().callbacks),
        startWorker: () => ({ stop() {} }),
        stackChanged: (status: StackStatus) => statuses.push(status),
      },
      hostConfig,
    );

    try {
      expect(statuses).toEqual([runtime.stackStatus()]);
      expect(statuses[0].lastRefresh).toBeUndefined();
      expect(statuses[0].mismatches).toEqual([]);
    } finally {
      runtime.free();
    }
  });

  it("tells a host without fetchStackDescriptor of a chain that restarted", async () => {
    // A stack can restart its chains while a page stays open. A host that
    // does not fetch the descriptor still has to keep its own features off
    // such a chain, so what the chain answered has to reach `stackChanged`
    // in the shape `StackMismatch` documents.
    const { initSync, WasmPairingHostRuntime } = await import(glueUrl.href);
    const { createWasmRawCallbacks } =
      await import("../generated/host-callbacks-adapter.js");
    initSync({ module: readFileSync(wasmUrl) });
    const { productId, ...hostConfig } = bundledRuntimeConfig();
    const statuses: StackStatus[] = [];
    let mismatchReported = () => {};
    const mismatchReport = new Promise<void>(
      (resolve) => (mismatchReported = resolve),
    );
    const mock = createMockHost();
    const restarted = `0x${"ab".repeat(32)}`;
    mock.callbacks.chain.connect = async () => chainWithGenesis(restarted);
    const runtime = await WasmPairingHostRuntime.create(
      {
        ...createWasmRawCallbacks(mock.callbacks),
        startWorker: () => ({ stop() {} }),
        stackChanged: (status: StackStatus) => {
          statuses.push(status);
          if (status.mismatches.length > 0) mismatchReported();
        },
      },
      hostConfig,
    );
    const channel = new MessageChannel();
    const core = runtime.productRuntime(
      { productId },
      { emitFrame: (frame: Uint8Array) => channel.port1.postMessage(frame) },
    );
    channel.port1.onmessage = (event: MessageEvent) =>
      void core.receiveFrame(event.data);
    channel.port1.start();
    const provider = createMessagePortProvider(channel.port2);
    const client = createClient(createTransport(provider));
    const people = JSON.parse(statuses[0].descriptor).chains.find(
      (chain: { role: string }) => chain.role === "People",
    );

    try {
      const answer = await client.chain.getSpecGenesisHash({
        genesisHash: people.genesisHash,
      });
      // A task of the core's own sends the report, in no set order with the
      // answer.
      let giveUp: ReturnType<typeof setTimeout> | undefined;
      await Promise.race([
        mismatchReport,
        new Promise((_, reject) => {
          giveUp = setTimeout(
            () => reject(new Error("no status listed the mismatch")),
            2000,
          );
        }),
      ]);
      clearTimeout(giveUp);

      // The call fails as a host failure, and the mismatch names People:
      // together they show it was this chain's connection the core refused.
      expect([
        answer.isErr() && answer.error.tag,
        statuses.map((status) => status.mismatches),
      ]).toEqual([
        "HostFailure",
        [
          [],
          [
            {
              kind: "genesisHash",
              role: "People",
              named: people.genesisHash,
              answered: restarted,
            },
          ],
        ],
      ]);
    } finally {
      provider.dispose();
      core.dispose();
      runtime.free();
      channel.port1.close();
      channel.port2.close();
    }
  });

  it("tells a host of its stack only once the runtime exists", async () => {
    // A config the core refuses must not leave the host holding the status of
    // a runtime that was never built.
    const { initSync, WasmPairingHostRuntime } = await import(glueUrl.href);
    const { createWasmRawCallbacks } =
      await import("../generated/host-callbacks-adapter.js");
    initSync({ module: readFileSync(wasmUrl) });
    const {
      productId: _productId,
      pairing: _pairing,
      ...withoutPairing
    } = bundledRuntimeConfig();
    const statuses: StackStatus[] = [];

    await expect(
      WasmPairingHostRuntime.create(
        {
          ...createWasmRawCallbacks(createMockHost().callbacks),
          startWorker: () => ({ stop() {} }),
          stackChanged: (status: StackStatus) => statuses.push(status),
        },
        withoutPairing,
      ),
    ).rejects.toThrow("runtimeConfig.pairing");
    expect(statuses).toEqual([]);
  });

  it("isolates one real-core boot from the next through reset()", async () => {
    // The surface-agreement test proves the Rust and JS mocks expose the same
    // control methods. It cannot prove those methods hold against a real core.
    // Test isolation is the property a product suite actually depends on: a
    // recording made while one core ran must not leak into the next case.
    const { initSync, WasmPairingHostRuntime } = await import(glueUrl.href);
    const { createWasmRawCallbacks } =
      await import("../generated/host-callbacks-adapter.js");
    initSync({ module: readFileSync(wasmUrl) });

    const mock = createMockHost();
    const { productId, ...hostConfig } = bundledRuntimeConfig();
    const boot = async () => {
      const runtime = await WasmPairingHostRuntime.create(
        {
          ...createWasmRawCallbacks(mock.callbacks),
          startWorker: () => ({ stop() {} }),
        },
        hostConfig,
      );
      runtime.productRuntime({ productId }, { emitFrame: () => {} });
      await new Promise((resolve) => setTimeout(resolve, 200));
    };

    // A real core boot leaves state behind in the mock's storage: it reads its
    // auth session, and anything a test seeded is still there.
    mock.seedPreimage(new Uint8Array([1, 2, 3]));
    await boot();
    expect(mock.getPreimages()).toHaveLength(1);

    mock.reset();

    // The same mock must now be as good as new for a second core.
    expect(mock.getPreimages()).toEqual([]);
    expect(mock.reviews()).toEqual([]);
    expect(mock.getPermissionLog()).toEqual([]);
    await boot();
    expect(
      mock.getPreimages(),
      "a second core boot must not resurrect what reset() cleared",
    ).toEqual([]);
  });
});
