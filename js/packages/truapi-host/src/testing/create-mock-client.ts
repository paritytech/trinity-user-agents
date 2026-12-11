// One call to get a product client talking to a real core over a mocked host.
//
// The Playwright fixture drives a product that lives in an iframe, which is
// what an end-to-end suite needs. This is the other shape: no iframe, no
// browser automation, both ends of the wire in one process. A product's own
// unit tests get a `TrUApiClient` that behaves like the production one --
// same transport, same SCALE frames, same dispatcher -- with the host seam
// mocked underneath and its recordings available for assertions.
//
//   client  --MessagePort-->  core (WASM)  -->  createMockHost callbacks
//     ^                                              |
//     +---------------- assertions on ---------------+
//
// It uses a real `MessageChannel`, so the wire is the production transport
// rather than a direct function call. What it does NOT exercise is the iframe
// boundary and the browser's origin checks; the fixture covers those.

import type { ExecutableKind, ProductId } from "@parity/truapi";
import {
  createClient,
  createMessagePortProvider,
  createTransport,
} from "@parity/truapi";
import type { TrUApiClient } from "@parity/truapi";

import {
  createMockHost,
  mockRuntimeConfig,
  type MockHost,
  type MockHostConfig,
  type MockRuntimeConfig,
} from "../web/create-mock-host.js";
import { stackGenesisHashes } from "./networks.js";
import {
  resolveAccount,
  type DevAccount,
  type DevAccountName,
} from "./dev-accounts.js";

/** Options for {@link createMockClient}. */
export interface MockClientOptions {
  /** Behaviour knobs forwarded to {@link createMockHost}. */
  mock?: MockHostConfig;
  /** Overrides merged into {@link mockRuntimeConfig}. */
  runtimeConfig?: Partial<MockRuntimeConfig>;
  /** Account the host signs as. Defaults to `"alice"`. */
  account?: DevAccountName | DevAccount;
  /**
   * How the product runs. Defaults to `"App"`. The core serves Chat only to a
   * `"Worker"`.
   */
  executionKind?: ExecutableKind;
  /**
   * Resolved WASM entry.
   *
   * Defaults to the signing-enabled `testing` bundle resolved against this
   * module, which is what a product's own test run needs: unlike the browser
   * host page, there is no server here mapping `/wasm/` onto disk.
   */
  wasmUrl?: string;
}

/** A product client wired to a mock host, plus the mock for assertions. */
export interface MockClient {
  /** The client a product uses -- the same object it gets in production. */
  client: TrUApiClient;
  /** The mock host, exposing its recordings and control surface. */
  host: MockHost;
  /** Tear down the core, the channel and the client. */
  dispose(): void;
}

/**
 * Build a product client against a mock host and a real core.
 *
 * ```ts
 * const { client, host, dispose } = await createMockClient();
 * await client.navigation.navigateTo({ url: "https://example.invalid" });
 * expect(host.getNavigationLog()).toEqual(["https://example.invalid"]);
 * dispose();
 * ```
 */
export async function createMockClient(
  options: MockClientOptions = {},
): Promise<MockClient> {
  const wasmUrl =
    options.wasmUrl ??
    new URL("../../dist/wasm/testing/truapi_server.js", import.meta.url).href;
  const glue = (await import(/* @vite-ignore */ wasmUrl)) as {
    default: () => Promise<unknown>;
    WasmSigningHostRuntime: {
      create(callbacks: unknown, config: unknown): Promise<SigningRuntime>;
    };
  };
  await glue.default();

  const { createWasmRawCallbacks } =
    await import("../generated/host-callbacks-adapter.js");

  const { productId: requestedProduct, ...hostConfig } = mockRuntimeConfig(
    options.runtimeConfig ?? {},
  );
  const host = createMockHost({
    servedChains: stackGenesisHashes(hostConfig.testStack),
    ...options.mock,
  });
  const workerStart = Promise.withResolvers<WorkerAttempt>();
  const runtime = await glue.WasmSigningHostRuntime.create(
    {
      // Supplied outside the generated adapter, as the worker runtime does.
      ...createWasmRawCallbacks(host.callbacks),
      startWorker(attempt: WorkerAttempt) {
        workerStart.resolve(attempt);
        return { stop() {} };
      },
    },
    hostConfig,
  );

  const account = resolveAccount(options.account ?? "alice");
  await runtime.activateLocalSession(account.entropy);

  // A suite names its product as it likes, and the core opens a product only
  // under an id the test stack serves, so ask for that id first.
  const productId = runtime.parseProductId(requestedProduct);

  // Both ends in one process, but still over a real MessagePort: the frames
  // crossing here are the same bytes that cross an iframe boundary.
  const channel = new MessageChannel();
  const sink = {
    emitFrame(frame: Uint8Array) {
      channel.port1.postMessage(frame);
    },
  };
  let claim: WorkerClaim | undefined;
  let core: ProductCore;
  if (options.executionKind === "Worker") {
    // The core opens a worker's connection only for a start it asked for.
    claim = runtime.claimWorker(productId);
    if (!claim) throw new Error(`the core runs no worker for ${productId}`);
    const attempt = await workerStart.promise;
    core = attempt.openExecution(sink);
    attempt.moduleStarted();
  } else {
    core = runtime.productRuntime(
      { productId, executionKind: options.executionKind },
      sink,
    );
  }
  channel.port1.onmessage = (event: MessageEvent) => {
    const frame = event.data;
    if (frame instanceof Uint8Array) void core.receiveFrame(frame);
  };
  channel.port1.start();

  const provider = createMessagePortProvider(channel.port2);
  const transport = createTransport(provider);
  const client = createClient(transport);

  return {
    client,
    host,
    dispose() {
      provider.dispose();
      claim?.release();
      core.dispose();
      // The core stops a host's workers when the host is freed, so the client
      // holds the host until here.
      runtime.free();
      channel.port1.close();
      channel.port2.close();
    },
  };
}

/** The subset of the generated signing runtime this module drives. */
interface SigningRuntime {
  activateLocalSession(secret: Uint8Array): Promise<void>;
  parseProductId(name: string): ProductId;
  productRuntime(
    product: { productId: ProductId; executionKind?: ExecutableKind },
    sink: FrameSink,
  ): ProductCore;
  claimWorker(productId: ProductId): WorkerClaim | undefined;
  free(): void;
}

interface FrameSink {
  emitFrame(frame: Uint8Array): void;
}

/** What keeps a product's worker running until it is released. */
interface WorkerClaim {
  release(): void;
}

/** The subset of one worker start this module drives. */
interface WorkerAttempt {
  openExecution(sink: FrameSink): ProductCore;
  moduleStarted(): void;
}

/** The subset of a per-product core this module drives. */
interface ProductCore {
  receiveFrame(frame: Uint8Array): Promise<void>;
  dispose(): void;
}
