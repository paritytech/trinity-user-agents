import type {
  ExecutableKind,
  HostChatActionSubscribeItem,
  HostRendererActionSubscribeItem,
  ProductId,
  ProductRendererRenderRequest,
  RendererNode,
} from "@parity/truapi";
import type { StackStatus } from "./runtime.js";
import type { PermissionAuthorizationRuntime } from "./worker-permission-authorization.js";

/** A live renderer observation with explicit cancellation and handle release. */
export interface WorkerRendererSubscription {
  cancel(): void;
  uniffiDestroy(): void;
}

/** Product controls expressed in the same canonical values as the SDK. */
export interface WorkerProductRuntime {
  receiveFrame(frame: Uint8Array): Promise<void>;
  dispose(): void;
  uniffiDestroy(): void;
  publishChatAction(action: HostChatActionSubscribeItem): void;
  publishRendererAction(item: HostRendererActionSubscribeItem): void;
  render(
    request: ProductRendererRenderRequest,
    onUpdate: (node: RendererNode) => void,
    onComplete: () => void,
    onError: (reason: string) => void,
  ): WorkerRendererSubscription;
}

export type WorkerTransition = "Start" | "Stop";

/** Host-selected identity for one product connection. */
export interface ProductConfiguration {
  productId: ProductId;
  executionKind?: ExecutableKind;
}

/** Transport callbacks retained until a product connection is disposed. */
export interface ProductCallbacks {
  emitFrame(frame: Uint8Array): void;
  dispose?(): void;
  debugEmit?(channelId: string, direction: string, frame: Uint8Array): void;
}

export interface WorkerHostRuntime extends PermissionAuthorizationRuntime {
  productRuntime(
    product: ProductConfiguration,
    callbacks: ProductCallbacks,
  ): WorkerProductRuntime;
  disconnectSession(): Promise<void>;
  stackStatus(): StackStatus | undefined;
  refreshStack(): void;
  setSubmitPreimagesLocally?(local: boolean): void;
  parseProductId(name: string): ProductId;
  claimWorker(
    productId: ProductId,
  ): { release(): void; uniffiDestroy(): void } | undefined;
  workerExited(productId: ProductId): void;
  clearProductState(productId: ProductId): Promise<void>;
  hasTrustedRemotePermissions(productId: ProductId): boolean;
  uniffiDestroy(): void;
}

export interface WorkerPairingHostRuntime extends WorkerHostRuntime {
  cancelPairing(): void;
  notifySessionStoreChanged(): void;
  sessionChatIdentityKey(): Uint8Array | undefined;
  deviceStatementKey(): Uint8Array | undefined;
  deviceEncryptionKey(): Promise<Uint8Array | undefined>;
  productSubtreePublicKey(
    productId: ProductId,
    timeoutMs?: number,
  ): Promise<Uint8Array | undefined>;
  activateStoredSession(): Promise<void>;
  activateExternalSession(blob: Uint8Array): Promise<void>;
  resetSessionState(): Promise<void>;
}

export interface WorkerSigningHostRuntime extends WorkerHostRuntime {
  productSubtreePublicKey(productId: ProductId): Uint8Array | undefined;
  activateLocalSession(secret: Uint8Array): Promise<void>;
  activateLocalSessionWithIdentity(
    secret: Uint8Array,
    liteUsername?: string,
  ): Promise<void>;
  setGrantAllowancesUnchecked?(granted: boolean): void;
  setWithheldResources?(tags: string[]): void;
}
