import { pathToFileURL } from "node:url";
import { inspect } from "node:util";
import {
  asProductId,
  type ProductId,
  type ProductAccountId,
  type TrUApiClient,
} from "../../../../js/packages/truapi/src/index.ts";
import { getClientSync } from "../../../../js/packages/truapi/src/sandbox.ts";
import { createHostConnection } from "../../../../js/container/src/host-connection.ts";
import { createPermissionAuthorization } from "../../../../js/container/src/network-transport.ts";
import { freezePermissionRuntime } from "../../../../js/container/src/permission-runtime.ts";
import { installFetchGate } from "../../../../js/container/src/network.ts";
import { installWebSocketGate } from "../../../../js/container/src/websocket.ts";
import { installXhrGate } from "../../../../js/container/src/xhr.ts";
import {
  freezeValue,
  reportLockdownFailures,
} from "../../../../js/container/src/freeze.ts";
import { createFrameProviderFactory } from "./ws-provider.ts";

/// The host context injected alongside `truapi`. It only exposes what a script
/// can't get from `truapi` alone: the product id the host serves, so product
/// accounts stay in sync with `--product-id` (hardcoding a mismatched id fails
/// signing with `PermissionDenied`). Use `console.log` / `throw` for the rest.
export interface HostContext {
  /** The product id this host serves (its `--product-id`). */
  productId: ProductId;
  /** A product account id for `derivationIndex` (default 0) under this product. */
  productAccount(index?: number): ProductAccountId;
}

declare global {
  // eslint-disable-next-line no-var
  var truapi: TrUApiClient;
  // eslint-disable-next-line no-var
  var host: HostContext;
  // Playground examples receive this helper from `runExample`; expose the
  // same contract to directly imported CLI scripts.
  // eslint-disable-next-line no-var
  var assert: (condition: unknown, ...message: unknown[]) => asserts condition;
}

function requireEnv(name: string): string {
  const value = process.env[name];
  if (!value) throw new Error(`${name} must be set`);
  return value;
}

async function main() {
  const frameUrl = requireEnv("TRUAPI_FRAME_URL");
  const productId = asProductId(requireEnv("TRUAPI_PRODUCT_ID"));
  const scriptPath = requireEnv("TRUAPI_SCRIPT");
  const connection = createHostConnection(
    frameUrl,
    createFrameProviderFactory(),
  );
  const context: HostContext = {
    productId,
    productAccount: (index = 0) => ({
      dotNsIdentifier: productId,
      derivationIndex: { tag: "Index", value: index },
    }),
  };
  globalThis.host = context;
  globalThis.assert = (condition: unknown, ...message: unknown[]) => {
    if (condition) return;
    const detail = message
      .map((value) =>
        typeof value === "string"
          ? value
          : inspect(value, { colors: false, depth: 5 }),
      )
      .join(" ");
    throw new Error(detail || "assertion failed");
  };

  freezePermissionRuntime();
  freezeValue(globalThis, "window", globalThis);
  freezeValue(globalThis, "top", globalThis);
  freezeValue(globalThis, "__HOST_WEBVIEW_MARK__", true);
  freezeValue(
    globalThis,
    "__HOST_API_TRANSPORT__",
    Object.freeze(connection.transport),
  );
  Object.defineProperty(globalThis, "__HOST_API_PORT__", {
    get: () => connection.legacyPort,
    set() {},
    configurable: false,
  });

  const authorization = createPermissionAuthorization(
    globalThis as Window & typeof globalThis,
    connection.internal,
  );
  installFetchGate(globalThis, authorization.network);
  installWebSocketGate(globalThis, authorization.network);
  installXhrGate(globalThis, authorization.network);
  reportLockdownFailures();

  if (process.env.TRUAPI_SCRIPT_EXECUTION === "worker")
    return runWorker(connection, frameUrl, scriptPath, context);

  const client = getClientSync();
  if (!client) throw new Error("No client over the injected host transport");
  globalThis.truapi = client;
  const timer = setTimeout(() => {
    console.error(`[runner] timed out connecting to ${frameUrl}`);
    process.exit(2);
  }, CONNECT_TIMEOUT_MS);
  try {
    const handshake = await client.system.handshake();
    if (handshake.isErr())
      throw new Error("Host connection failed", { cause: handshake.error });
    clearTimeout(timer);
    await runScript(scriptPath, context);
  } finally {
    clearTimeout(timer);
    connection.dispose();
  }
}

/** How long a script's host connection has to come up. */
const CONNECT_TIMEOUT_MS = 15_000;

/**
 * Run a Worker until the host drops its connection. The core sends a worker
 * its calls as soon as the connection lands, and the injected transport
 * holds one subscriber, so the runner opens nothing itself: the worker's
 * own SDK is the only client, and dials and handshakes when it first uses
 * the transport (or the legacy port). `truapi` is built on first use, for
 * scripts that use the runner's client rather than bundling an SDK.
 */
async function runWorker(
  connection: ReturnType<typeof createHostConnection>,
  frameUrl: string,
  scriptPath: string,
  context: HostContext,
) {
  Object.defineProperty(globalThis, "truapi", {
    get: () => {
      const client = getClientSync();
      if (!client)
        throw new Error("No client over the injected host transport");
      return client;
    },
    set() {},
    configurable: false,
  });
  let connected = false;
  const timer = setTimeout(() => {
    console.error(`[runner] timed out connecting to ${frameUrl}`);
    process.exit(2);
  }, CONNECT_TIMEOUT_MS);
  let unsubscribe = () => {};
  const ended = new Promise<void>((resolve) => {
    unsubscribe = connection.subscribeConnectionStatus((status) => {
      if (status === "connected") {
        connected = true;
        clearTimeout(timer);
      } else if (status === "disconnected" && connected) resolve();
    });
  });
  try {
    await runScript(scriptPath, context);
    await ended;
  } finally {
    clearTimeout(timer);
    unsubscribe();
    connection.dispose();
  }
}

/** Import the script from its directory and run its default export. */
async function runScript(scriptPath: string, context: HostContext) {
  if (process.env.TRUAPI_SCRIPT_CWD)
    process.chdir(process.env.TRUAPI_SCRIPT_CWD);
  const module = await import(pathToFileURL(scriptPath).href);
  if (typeof module.default === "function") await module.default(context);
}

main().then(
  () => process.exit(0),
  (error) => {
    const message = String(error);
    const detail = inspect(error, { colors: false, depth: 5 });
    console.error(
      `[script error] ${detail.includes(message) ? detail : `${message}\n${detail}`}`,
    );
    process.exit(1);
  },
);
