import type { RuntimeEnvironment } from "./wasm/web/truapi.js";

type RuntimeBindings = Pick<
  typeof import("./wasm/web/truapi.js"),
  | "ConsoleLogLevel"
  | "RuntimeEnvironmentError"
  | "installRuntimeEnvironment"
  | "runExecutor"
>;

interface VerifiableModule {
  default(input: { module_or_path: Uint8Array }): Promise<unknown>;
  member(entropy: Uint8Array): Uint8Array;
  sign(entropy: Uint8Array, message: Uint8Array): Uint8Array;
  alias(entropy: Uint8Array, context: Uint8Array): Uint8Array;
  prove(
    entropy: Uint8Array,
    domain: number,
    member: Uint8Array,
    members: Uint8Array,
    context: Uint8Array,
    message: Uint8Array,
  ): Uint8Array;
  prove_multi_context(
    entropy: Uint8Array,
    domain: number,
    member: Uint8Array,
    members: Uint8Array,
    contexts: Uint8Array,
    message: Uint8Array,
  ): Uint8Array;
}

/** Bundled VRF assets, named by literal URLs in the host's module loader. */
export interface VrfAssets {
  wasm: URL;
  glue: URL;
}

/** Owns the executor for an entire core module, across all its host runtimes. */
export interface RuntimeEnvironmentHandle {
  completed: Promise<void>;
  /** Stop only when unloading the module; individual runtimes share it. */
  shutdown(): void;
}

const environments = new WeakMap<RuntimeBindings, RuntimeEnvironmentHandle>();

/** Install host services and start background execution before creating a runtime. */
export function initializeRuntimeEnvironment(
  bindings: RuntimeBindings,
  assets: VrfAssets,
): RuntimeEnvironmentHandle {
  const installed = environments.get(bindings);
  if (installed) return installed;

  let verifiable: VerifiableModule | undefined;
  const loaded = (): VerifiableModule => {
    if (!verifiable) throw new Error("the ring-VRF module has not started");
    return verifiable;
  };
  const hostError = (error: unknown) =>
    new bindings.RuntimeEnvironmentError.Host({
      reason: error instanceof Error ? error.message : String(error),
    });
  const call = (operation: () => Uint8Array): Uint8Array => {
    try {
      return operation();
    } catch (error) {
      throw hostError(error);
    }
  };

  const environment: RuntimeEnvironment = {
    unixTimeMillis: () => BigInt(Math.max(0, Math.trunc(Date.now()))),
    consoleLog(level, message) {
      switch (level) {
        case bindings.ConsoleLogLevel.Error:
          console.error(message);
          break;
        case bindings.ConsoleLogLevel.Warn:
          console.warn(message);
          break;
        case bindings.ConsoleLogLevel.Info:
          console.info(message);
          break;
        case bindings.ConsoleLogLevel.Debug:
          console.debug(message);
          break;
      }
    },
    async readVrfModule(options) {
      try {
        return await readModuleBytes(assets.wasm, options?.signal);
      } catch (error) {
        throw hostError(error);
      }
    },
    async startVrfModule(verifiedBytes, options) {
      try {
        options?.signal?.throwIfAborted();
        const module = (await import(
          /* @vite-ignore */ /* webpackIgnore: true */ assets.glue.href
        )) as VerifiableModule;
        options?.signal?.throwIfAborted();
        await module.default({ module_or_path: verifiedBytes });
        options?.signal?.throwIfAborted();
        verifiable = module;
      } catch (error) {
        throw hostError(error);
      }
    },
    vrfMember: (entropy) => call(() => loaded().member(entropy)),
    vrfSign: (entropy, message) => call(() => loaded().sign(entropy, message)),
    vrfAlias: (entropy, context) =>
      call(() => loaded().alias(entropy, context)),
    vrfProve: (entropy, domain, member, members, context, message) =>
      call(() =>
        loaded().prove(entropy, domain, member, members, context, message),
      ),
    vrfProveMultiContext: (
      entropy,
      domain,
      member,
      members,
      contexts,
      message,
    ) =>
      call(() =>
        loaded().prove_multi_context(
          entropy,
          domain,
          member,
          members,
          contexts,
          message,
        ),
      ),
  };
  bindings.installRuntimeEnvironment(environment);
  const controller = new AbortController();
  const completed = bindings
    .runExecutor({ signal: controller.signal })
    .catch((error: unknown) => {
      if (!controller.signal.aborted) throw error;
    });
  void completed.catch((error: unknown) => {
    console.error("[truapi] runtime executor stopped", error);
  });
  const handle = {
    completed,
    shutdown: () => controller.abort(),
  };
  environments.set(bindings, handle);
  return handle;
}

async function readModuleBytes(
  url: URL,
  signal?: AbortSignal,
): Promise<Uint8Array> {
  if (url.protocol === "file:") {
    const fsModule = "node:fs/promises";
    const { readFile } = (await import(
      /* @vite-ignore */ /* webpackIgnore: true */ fsModule
    )) as typeof import("node:fs/promises");
    return new Uint8Array(await readFile(url, { signal }));
  }
  const response = await fetch(url, { signal });
  if (!response.ok) {
    throw new Error(`${url}: ${response.status} ${response.statusText}`);
  }
  return new Uint8Array(await response.arrayBuffer());
}
