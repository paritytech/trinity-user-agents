import { createHostCallbackAdapter } from "./binding-callbacks.js";
import type { HostCallbackHooks } from "./binding-callbacks.js";
import type { CoreBindings } from "./core-loader.js";
import { createBindingConverters } from "./generated/binding-converters.js";
import type { HostCallbackBridge } from "./generated/host-callbacks-adapter.js";
import { hostConfiguration } from "./host-configuration.js";
import { errorMessage, notifyHost, toError } from "./error.js";
import type {
  WorkerHostRuntime,
  WorkerPairingHostRuntime,
  WorkerProductRuntime,
  WorkerSigningHostRuntime,
} from "./wasm-module.js";
import type * as Web from "./wasm/web/truapi.js";
import type * as Testing from "./wasm/testing/truapi.js";

import { stackCallbacks, stackStatus } from "./stack-bindings.js";
import type { StackCallbacks } from "./runtime.js";

export interface HostRuntimeHooks
  extends Omit<HostCallbackHooks, "stack" | "stackFetch">, StackCallbacks {}

type Host =
  | Web.PairingHostRuntime
  | Testing.PairingHostRuntime
  | Testing.SigningHostRuntime;
type Adapter = Awaited<ReturnType<typeof createHostCallbackAdapter>>;

function productRuntime(
  bindings: CoreBindings,
  core: Web.ProductExecution,
): WorkerProductRuntime {
  const convert = createBindingConverters(bindings);
  return {
    receiveFrame: (frame) => core.receiveFrame(frame),
    dispose: () => core.dispose(),
    uniffiDestroy: () => core.uniffiDestroy(),
    publishChatAction: (action) =>
      core.publishChatAction(convert.toHostChatActionSubscribeItem(action)),
    publishRendererAction: (item) =>
      core.publishRendererAction(
        convert.toHostRendererActionSubscribeItem(item),
      ),
    render(request, onUpdate, onComplete, onError) {
      return core.render(convert.toProductRendererRenderRequest(request), {
        onUpdate: (node) =>
          notifyHost(() => onUpdate(convert.fromRendererNode(node))),
        onComplete: () => notifyHost(onComplete),
        onError: (reason) => notifyHost(() => onError(reason)),
      });
    },
  };
}

function commonRuntime(
  bindings: CoreBindings,
  runtime: Host,
  adapter: Adapter,
): WorkerHostRuntime {
  const convert = createBindingConverters(bindings);
  let destroyed = false;
  return {
    productRuntime(product, callbacks) {
      try {
        const core = runtime.productRuntime(
          {
            productId: product.productId,
            executionKind: convert.toExecutableKind(
              product.executionKind ?? "App",
            ),
          },
          {
            emitFrame: (frame) => notifyHost(() => callbacks.emitFrame(frame)),
            dispose() {
              try {
                callbacks.dispose?.();
              } catch (error) {
                throw new bindings.HostRejection.Rejected({
                  reason: errorMessage(error),
                });
              }
            },
          },
          callbacks.debugEmit
            ? {
                frame: (channelId, direction, frame) =>
                  notifyHost(() =>
                    callbacks.debugEmit?.(channelId, direction, frame),
                  ),
              }
            : undefined,
        );
        return productRuntime(bindings, core);
      } catch (error) {
        throw toError(error);
      }
    },
    disconnectSession: () => runtime.disconnectSession(),
    stackStatus: () => {
      const status = runtime.stackStatus();
      return status && stackStatus(status);
    },
    refreshStack: () => runtime.refreshStack(),
    parseProductId(name) {
      try {
        return runtime.parseProductId(name);
      } catch (error) {
        throw toError(error);
      }
    },
    claimWorker: (productId) => runtime.claimWorker(productId),
    workerExited: (productId) => runtime.workerExited(productId),
    clearProductState: (productId) => runtime.clearProductState(productId),
    hasTrustedRemotePermissions: (productId) =>
      runtime.hasTrustedRemotePermissions(productId),
    permissionAuthorizationStatus: async (productId, request) =>
      convert.fromPermissionAuthorizationStatus(
        await runtime.permissionAuthorizationStatus(
          productId,
          convert.toPermissionAuthorizationRequest(request),
        ),
      ),
    permissionAuthorizationStatuses: async (productId, requests) =>
      (
        await runtime.permissionAuthorizationStatuses(
          productId,
          requests.map(convert.toPermissionAuthorizationRequest),
        )
      ).map(convert.fromPermissionAuthorizationStatus),
    setPermissionAuthorizationStatus: (productId, request, status) =>
      runtime.setPermissionAuthorizationStatus(
        productId,
        convert.toPermissionAuthorizationRequest(request),
        convert.toPermissionAuthorizationStatus(status),
      ),
    ...("setSubmitPreimagesLocally" in runtime
      ? {
          setSubmitPreimagesLocally: (local: boolean) =>
            runtime.setSubmitPreimagesLocally(local),
        }
      : {}),
    uniffiDestroy() {
      if (destroyed) return;
      destroyed = true;
      runtime.uniffiDestroy();
      adapter.dispose();
    },
  };
}

/** Construct a pairing host using generated bindings and the host's platform callbacks. */
export async function createPairingHost(
  bindings: CoreBindings,
  bridge: HostCallbackBridge,
  configuration: unknown,
  hooks: HostRuntimeHooks = {},
): Promise<WorkerPairingHostRuntime> {
  const config = hostConfiguration(bindings, configuration);
  const adapter = await createHostCallbackAdapter(bindings, bridge, {
    ...hooks,
    stack: stackCallbacks(bindings, hooks),
    stackFetch: Boolean(hooks.fetchStackDescriptor),
  });
  try {
    let runtime: Web.PairingHostRuntime | Testing.PairingHostRuntime;
    if ("SigningHostRuntime" in bindings) {
      runtime = await bindings.PairingHostRuntime.create(
        adapter.callbacks,
        adapter.events,
        adapter.capabilities,
        config,
      );
    } else {
      if (config.stack.tag !== "Bundled")
        throw new Error("a production host requires a bundled stack");
      runtime = await bindings.PairingHostRuntime.create(
        adapter.callbacks,
        adapter.events,
        adapter.capabilities,
        {
          ...config,
          stack: new bindings.HostStack.Bundled(config.stack.inner),
        },
      );
    }
    return {
      ...commonRuntime(bindings, runtime, adapter),
      cancelPairing: () => runtime.cancelPairing(),
      notifySessionStoreChanged: () => runtime.notifySessionStoreChanged(),
      sessionChatIdentityKey: () => runtime.sessionChatIdentityKey(),
      deviceStatementKey: () => runtime.deviceStatementKey(),
      deviceEncryptionKey: () => runtime.deviceEncryptionKey(),
      productSubtreePublicKey: (productId, timeoutMs) =>
        runtime.productSubtreePublicKey(productId, timeoutMs),
      activateStoredSession: () => runtime.activateStoredSession(),
      activateExternalSession: (blob) => runtime.activateExternalSession(blob),
      resetSessionState: () => runtime.resetSessionState(),
    };
  } catch (error) {
    adapter.dispose();
    throw new Error(errorMessage(error), { cause: error });
  }
}

/** Construct a signing host from a bundle that includes local account authority. */
export async function createSigningHost(
  bindings: CoreBindings,
  bridge: HostCallbackBridge,
  configuration: unknown,
  hooks: HostRuntimeHooks = {},
): Promise<WorkerSigningHostRuntime> {
  if (!("SigningHostRuntime" in bindings))
    throw new Error(
      "this core bundle has no signing host; use the testing bundle",
    );
  const config = hostConfiguration(bindings, configuration);
  const adapter = await createHostCallbackAdapter(bindings, bridge, {
    ...hooks,
    stack: stackCallbacks(bindings, hooks),
    stackFetch: Boolean(hooks.fetchStackDescriptor),
  });
  try {
    const runtime = await bindings.SigningHostRuntime.create(
      adapter.callbacks,
      adapter.events,
      adapter.capabilities,
      config,
    );
    return {
      ...commonRuntime(bindings, runtime, adapter),
      productSubtreePublicKey: (productId) =>
        runtime.productSubtreePublicKey(productId),
      activateLocalSession: (secret) => runtime.activateLocalSession(secret),
      activateLocalSessionWithIdentity: (secret, username) =>
        runtime.activateLocalSessionWithIdentity(secret, username),
      setGrantAllowancesUnchecked: (granted) =>
        runtime.setGrantAllowancesUnchecked(granted),
      setWithheldResources: (tags) => runtime.setWithheldResources(tags),
    };
  } catch (error) {
    adapter.dispose();
    throw new Error(errorMessage(error), { cause: error });
  }
}
