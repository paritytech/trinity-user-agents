// Shape of the web-targeted truapi WASM bundle. `make wasm` writes the
// wasm-pack glue and its `.wasm` payload to `dist/wasm/web/`; the ambient
// declaration in `src/wasm/web/truapi_server.d.ts` types that module against
// these interfaces so the worker can name it in a statically analysable import.

import type { ProductId } from "@parity/truapi";
import type { PermissionAuthorizationRuntime } from "./worker-permission-authorization.js";
import type {
  NotificationClaim,
  StatementAccountClaim,
} from "./worker-protocol.js";

/** Cancellable handle on one live render stream inside the core. */
export interface WorkerRendererSubscription {
  cancel(): void;
  free(): void;
}

/** One product-scoped core inside the worker. */
export interface WorkerProductRuntime {
  receiveFrame(frame: Uint8Array): Promise<void>;
  /** Drop cached contact handles after a contact is removed or blocked. */
  notifyContactsChanged(): void;
  dispose(): void;
  free(): void;
  /** Throws when the connection may not reach Chat. */
  publishChatAction(action: Uint8Array): void;
  /**
   * Publish one action triggered inside a product-rendered body, as a
   * SCALE-encoded `HostRendererActionSubscribeItem`. Throws when the
   * connection may not reach the product's renderer.
   */
  publishRendererAction(item: Uint8Array): void;
  /**
   * Start the host-initiated render subscription for one body. `request` is a
   * SCALE-encoded `ProductRendererRenderRequest`. `onUpdate` receives each
   * SCALE-encoded `RendererNode`, then exactly one of `onComplete` (last tree
   * stands) or `onError` (the product could not serve the render; the last
   * tree is partial). Terminals never arrive during the call itself; a request
   * the core refuses outright throws instead.
   */
  render(
    request: Uint8Array,
    onUpdate: (node: Uint8Array) => void,
    onComplete: () => void,
    onError: (reason: string) => void,
  ): WorkerRendererSubscription;
}

/** What the host does with a product's worker after demand on it changed. */
export type WorkerTransition = "Start" | "Stop";

/** The long-lived runtime product cores are created from, in either role. */
export interface WorkerHostRuntime extends PermissionAuthorizationRuntime {
  productRuntime(
    product: unknown,
    coreCallbacks: unknown,
  ): WorkerProductRuntime;
  disconnectSession(): Promise<void>;
  notifyContactsChanged(): void;
  /**
   * The handles this user knows `accounts` by under the current session, the
   * ones `contacts.pick` gives a product. `accounts` holds 32-byte accounts
   * back to back and so does the answer, in the same order. Undefined without
   * a session; throws for input that is not whole accounts. Writes no cache.
   * Absent from a core built before it existed.
   */
  contactHandles?(
    productId: string,
    accounts: Uint8Array,
  ): Uint8Array | undefined;
  /** Only on a core built with `test-host`. */
  setSubmitPreimagesLocally?(local: boolean): void;
  /**
   * The id the host's stack serves the product `name` names under. Throws for
   * a name it does not serve.
   */
  parseProductId(name: string): ProductId;
  /** Free the returned handle to release this consumer's reference. */
  claimWorker(productId: ProductId): { free(): void } | undefined;
  /**
   * Forget one product: its grants, Allow once answers and keys, and the
   * values it wrote to product storage.
   */
  clearProductState(productId: ProductId): Promise<void>;
  free(): void;
}

/** The pairing-host runtime: the user's keys live in a paired wallet. */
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

/**
 * The signing-host runtime, present only in the `testing` WASM bundle.
 *
 * A signing host owns the user's keys and establishes sessions from local
 * entropy rather than by pairing with a wallet. The production `web` bundle is
 * built without it on purpose, so this is optional on the module surface.
 */
export interface WorkerSigningHostRuntime extends WorkerHostRuntime {
  /** Derived from the active session root, so it never waits. */
  productSubtreePublicKey(productId: ProductId): Uint8Array | undefined;
  activateLocalSession(secret: Uint8Array): Promise<void>;
  /** Only on a core built with `wasm-signing-host`. */
  setGrantAllowancesUnchecked?(granted: boolean): void;
  /** Only on a core built with `wasm-signing-host`. */
  setWithheldResources?(tags: string[]): void;
  /**
   * Activate and give the session a display name, which is what
   * `account.get_user_id` answers with. Optional: a core built before this
   * entry point existed exposes only {@link activateLocalSession}.
   */
  activateLocalSessionWithIdentity?(
    secret: Uint8Array,
    liteUsername?: string | null,
  ): Promise<void>;
  /**
   * Register the 32-byte `target` as a notification statement account for
   * the current UTC day, proving the session's personhood; with `submit`
   * false, only ask the runtime whether it would accept the claim. Host
   * only.
   */
  claimNotificationAccount(
    target: Uint8Array,
    submit: boolean,
  ): Promise<NotificationClaim>;
  /**
   * Give `productId`'s own account at derivation index `Raw(index)` a
   * Statement Store allowance slot of the session's personhood for the
   * current UTC day; with `submit` false, only validate the claim. Host only.
   */
  claimProductStatementAccount(
    productId: string,
    index: Uint8Array,
    submit: boolean,
  ): Promise<StatementAccountClaim>;
  /** The host's backup statement account, 32 bytes. Host only. */
  backupAccount(): Uint8Array;
  /** A general Statement Store slot for the backup statement account; with `submit` false, only validate. Host only. */
  claimBackupStatementAccount(submit: boolean): Promise<StatementAccountClaim>;
  /** The backup statement account's signature over a backup pointer's unsigned signing payload. Refuses anything else. Host only. */
  signBackupPointer(payload: Uint8Array): Uint8Array;
  /** Store an encrypted backup snapshot on Bulletin; answers its 32-byte preimage key. Host only. */
  storeBackupBlob(value: Uint8Array): Promise<Uint8Array>;
  /**
   * PROTOTYPE. Sign an 80-byte field key binding as `productId`'s account at
   * `Raw(index)`; answers the 32-byte account then the 64-byte signature.
   * Host only.
   */
  signFieldKeyBinding(
    productId: string,
    index: Uint8Array,
    binding: Uint8Array,
  ): Uint8Array;
  /** PROTOTYPE. Whether `signature` is `account`'s field key binding of `binding` for `productId`. */
  verifyFieldKeyBinding(
    productId: string,
    account: Uint8Array,
    binding: Uint8Array,
    signature: Uint8Array,
  ): boolean;
}

/** Module surface the wasm-pack glue exports. */
export interface WasmModuleShape {
  default: (input?: unknown) => Promise<unknown>;
  /** Validate and normalize an identifier using the core's canonical parser. */
  parseProductId: (value: string) => ProductId;
  /**
   * Each runtime is built with `create`, which resolves once the core has read
   * its stack record from the host's core storage, or after a few seconds
   * without it.
   */
  WasmPairingHostRuntime: {
    create(
      callbacks: unknown,
      hostConfig: unknown,
    ): Promise<WorkerPairingHostRuntime>;
  };
  /** Only in the `testing` bundle; see {@link WorkerSigningHostRuntime}. */
  WasmSigningHostRuntime?: {
    create(
      callbacks: unknown,
      hostConfig: unknown,
    ): Promise<WorkerSigningHostRuntime>;
  };
  WasmProductRuntime: {
    create(
      callbacks: unknown,
      runtimeConfig: unknown,
    ): Promise<WorkerProductRuntime>;
  };
  setLogLevel?: (level: string) => void;
  /**
   * Derive a product account public key from that product's hard-subtree
   * public key and a SCALE-encoded `DerivationIndex`. Pure: no runtime or
   * session needed, so a host can call it after `default()` alone.
   */
  deriveProductAccountPublicKey: (
    productSubtreePublicKey: Uint8Array,
    derivationIndex: Uint8Array,
  ) => Uint8Array;
  /** SS58 address for a product account public key, at the core's prefix. */
  productAccountAddress: (publicKey: Uint8Array) => string;
  /**
   * The core's own `TRUAPI_WIRE_SCHEMA_HASH`, exported by `truapi`'s wasm
   * bridge. Optional because `dist/wasm/web/` is gitignored and built by hand, so
   * a stale bundle predating the export is a normal state to find at runtime; a
   * core that cannot vouch for its table streams frames without a `schema` stamp
   * and the debugger groups them without decoding.
   */
  wireSchemaHash?: () => string;
}
