// Wire format between the main thread (`createWebWorkerPairingHostRuntime`) and the
// Web Worker that hosts the truapi WASM runtime.
//
//   Main window / host JS
//   ┌─────────────────────────────────────────────────────────────────┐
//   │ createWebWorkerPairingHostRuntime                               │
//   │ host callbacks: storage, DOM prompts, chain provider, logging   │
//   └───────────────┬─────────────────────────────────────────────────┘
//                   │ MainToWorker: init, createCore, frame,
//                   │               callbackResponse, subscriptionItem,
//                   │               chainResponse
//                   v
//   Dedicated Worker
//   ┌─────────────────────────────────────────────────────────────────┐
//   │ shared truapi WasmPairingHostRuntime + product runtimes         │
//   │ generated raw-callback proxy                                    │
//   └───────────────┬─────────────────────────────────────────────────┘
//                   │ WorkerToMain: coreReady, frame, callbackRequest,
//                   │               subscriptionStart, chainConnect
//                   v
//   Main window dispatches those requests to the actual host callbacks.
//
// Frames (`kind: 'frame'`) carry SCALE-encoded `ProtocolMessage` bytes
// untouched in either direction. Everything else is a control message
// for callback dispatch, subscription bookkeeping, or chain connections.
//
// Frame bytes cross the boundary by structured clone, deliberately not as
// transferables: the sender keeps using its buffer (the worker side posts
// views into WASM memory) and frames are small, so the copy is the simpler
// safe choice.

import type { ProductId } from "@parity/truapi";
import type { OptionalCapabilities } from "./generated/worker-callbacks.js";
import type { LogLevel, PermissionAuthorizationStatus } from "./runtime.js";
import type {
  CallbackName,
  SubscriptionName,
} from "./generated/worker-callbacks.js";
/**
 * Generated callback-name unions used by the worker transport. They keep the
 * hand-written protocol aligned with the Rust platform callback catalog.
 */
export type {
  CallbackName,
  SubscriptionName,
} from "./generated/worker-callbacks.js";

/**
 * Positional arguments for a callback. The wasm core calls each callback
 * at a fixed arity; a uniform `unknown[]` keeps the wire protocol simple.
 */
export type CallbackArgs = readonly unknown[];

/**
 * Messages posted by the main window to the WASM worker. These either control
 * worker/core lifecycle, forward encoded TrUAPI frames into the core, or return
 * host callback/subscription/chain responses requested by the worker.
 */
/** Which host role a worker runtime plays. */
export type HostRole = "pairing" | "signing";

/**
 * A notification-account claim, as the signing host's core answers it: the
 * UTC day it is for, and whether the account was registered now, already
 * held this day's registration, or would be accepted (validation only).
 */
export interface NotificationClaim {
  period: number;
  outcome: "registered" | "alreadyRegistered" | "validated";
  seq: number;
  /** `"People"` or `"LitePeople"`; absent when the account was already registered. */
  collection?: string;
  /** The block the claim landed in, once registered now. */
  blockHash?: string;
}

/**
 * A product-account Statement Store claim, as the signing host's core
 * answers it: the account it derived, the UTC day the claim is for, and
 * whether the account got a slot now, already held one this day, or would be
 * accepted (validation only, nothing submitted).
 */
export interface StatementAccountClaim {
  /** The product account, `0x` hex. */
  account: string;
  period: number;
  outcome: "registered" | "alreadyAllocated" | "validated";
  seq: number;
  /** `"People"` or `"LitePeople"`. */
  collection: string;
  /** The block the claim landed in, once registered now. */
  blockHash?: string;
}

/**
 * One call on the host's backup accounts (signing hosts only): the backup
 * statement account's key, a general Statement Store slot for it, its
 * signature over a backup pointer, or a Bulletin store of an encrypted
 * snapshot.
 */
export type BackupCall =
  | { op: "account" }
  | { op: "claimSlot"; submit: boolean }
  | { op: "signPointer"; payload: Uint8Array }
  | { op: "storeBlob"; value: Uint8Array };

/** What a {@link BackupCall} answered, by the same `op`. */
export type BackupResult =
  | { op: "account"; account: Uint8Array }
  | { op: "claimSlot"; claim: StatementAccountClaim }
  | { op: "signPointer"; signature: Uint8Array }
  | { op: "storeBlob"; key: Uint8Array };

/**
 * PROTOTYPE. One call on the host's field key bindings (signing hosts only):
 * sign a binding as a product's account, or check one. See the core's
 * `host_logic::field_key_binding`.
 */
export type FieldKeyBindingCall =
  | { op: "sign"; productId: string; index: Uint8Array; binding: Uint8Array }
  | {
      op: "verify";
      productId: string;
      account: Uint8Array;
      binding: Uint8Array;
      signature: Uint8Array;
    };

/** What a {@link FieldKeyBindingCall} answered, by the same `op`. */
export type FieldKeyBindingResult =
  | { op: "sign"; account: Uint8Array; signature: Uint8Array }
  | { op: "verify"; valid: boolean };

export type MainToWorker =
  | {
      kind: "init";
      logLevel: LogLevel;
      hostConfig: unknown;
      /**
       * Optional capabilities the main-thread host serves. The worker proxies
       * only these, so the core sees the same capability set on both sides of
       * the boundary.
       */
      capabilities: OptionalCapabilities;
      // Dev-only: when set, the worker dials this debugger and streams tapped
      // frames to it. Null in production, so the host tap stays inert.
      debuggerUrl: string | null;
      /**
       * Which host role the worker constructs. Omitted means `"pairing"`, so a
       * host written before this existed behaves exactly as it did.
       *
       * `"signing"` needs the `testing` WASM bundle, which is the only one
       * built with a signing host in it.
       */
      role?: HostRole;
    }
  | { kind: "createCore"; coreId: number; product: unknown }
  | { kind: "disposeCore"; coreId: number }
  | { kind: "setLogLevel"; level: LogLevel }
  | { kind: "frame"; coreId: number; bytes: Uint8Array }
  | { kind: "disconnectSession"; requestId: number }
  | { kind: "parseProductId"; requestId: number; value: string }
  | { kind: "cancelPairing" }
  | { kind: "notifySessionStoreChanged" }
  | { kind: "notifyContactsChanged" }
  | { kind: "claimWorker"; claimId: number; productId: ProductId }
  | { kind: "releaseWorker"; claimId: number }
  | { kind: "activateStoredSession"; requestId: number }
  | { kind: "activateExternalSession"; requestId: number; blob: Uint8Array }
  /**
   * Establish a session from host-held entropy. Signing hosts only: a pairing
   * host has no local secret and answers this with an error.
   */
  | {
      kind: "activateLocalSession";
      requestId: number;
      secret: Uint8Array;
      /**
       * Display name to activate the session under. Absent activates without
       * one, which leaves the session with no primary username -- and
       * `account.get_user_id` answers `Unknown` rather than a name.
       */
      liteUsername?: string;
    }
  | {
      kind: "setGrantAllowancesUnchecked";
      requestId: number;
      /** Answer allocation as granted without performing it. */
      granted: boolean;
    }
  | {
      kind: "setSubmitPreimagesLocally";
      requestId: number;
      /** Keep preimage submissions in the core instead of the Bulletin chain. */
      local: boolean;
    }
  | {
      kind: "setWithheldResources";
      requestId: number;
      /** Resource tags answered as refused, replacing any earlier set. */
      tags: string[];
    }
  | { kind: "resetSessionState"; requestId: number }
  | { kind: "clearProductState"; requestId: number; productId: ProductId }
  | {
      kind: "getPermissionAuthorizationStatus";
      productId: ProductId;
      requestId: number;
      request: Uint8Array;
    }
  | {
      kind: "getPermissionAuthorizationStatuses";
      productId: ProductId;
      requestId: number;
      requests: Uint8Array[];
    }
  | {
      kind: "setPermissionAuthorizationStatus";
      productId: ProductId;
      requestId: number;
      request: Uint8Array;
      status: PermissionAuthorizationStatus;
    }
  | { kind: "getSessionChatIdentityKey"; requestId: number }
  /** Mint contact handles for 32-byte `accounts` packed back to back. */
  | {
      kind: "contactHandles";
      requestId: number;
      productId: string;
      accounts: Uint8Array;
    }
  /** Claim, or with `submit` false only validate, a notification account. Signing hosts only. */
  | {
      kind: "claimNotificationAccount";
      requestId: number;
      target: Uint8Array;
      submit: boolean;
    }
  /** Claim, or with `submit` false only validate, a product account's Statement Store slot. Signing hosts only. */
  | {
      kind: "claimProductStatementAccount";
      requestId: number;
      productId: string;
      index: Uint8Array;
      submit: boolean;
    }
  /** A call on the host's backup accounts. Signing hosts only. */
  | { kind: "backup"; requestId: number; call: BackupCall }
  /** A call on the host's field key bindings. Signing hosts only. */
  | { kind: "fieldKeyBinding"; requestId: number; call: FieldKeyBindingCall }
  | { kind: "getDeviceStatementKey"; requestId: number }
  | { kind: "getDeviceEncryptionKey"; requestId: number }
  | {
      kind: "getProductSubtreePublicKey";
      requestId: number;
      productId: ProductId;
      timeoutMs: number | undefined;
    }
  | {
      kind: "publishChatAction";
      coreId: number;
      requestId: number;
      /** SCALE-encoded `HostChatActionSubscribeItem`. */
      action: Uint8Array;
    }
  | {
      kind: "publishRendererAction";
      coreId: number;
      requestId: number;
      /** SCALE-encoded `HostRendererActionSubscribeItem`. */
      action: Uint8Array;
    }
  | {
      kind: "renderStart";
      coreId: number;
      renderId: number;
      /** SCALE-encoded `ProductRendererRenderRequest`. */
      request: Uint8Array;
    }
  | { kind: "renderStop"; renderId: number }
  | { kind: "callbackResponse"; requestId: number; ok: true; value: unknown }
  | { kind: "callbackResponse"; requestId: number; ok: false; error: string }
  | { kind: "subscriptionItem"; subId: number; value: unknown }
  | { kind: "subscriptionError"; subId: number; error: string }
  | { kind: "chainConnectAck"; connId: number; ok: true }
  | { kind: "chainConnectAck"; connId: number; ok: false; error: string }
  | { kind: "chainResponse"; connId: number; json: string }
  | { kind: "dispose" };

/**
 * Messages posted by the WASM worker back to the main window. These either
 * report worker lifecycle/errors, emit encoded TrUAPI frames from the core, or
 * request host callbacks, subscriptions, and chain-provider operations.
 */
export type WorkerToMain =
  | { kind: "loaded" }
  | {
      kind: "ready";
      /**
       * The encoding core's wire-schema hash, when it reports one. The page needs
       * it to stamp an in-host debugger tap with the same identity a dialing host
       * puts on a standalone envelope; without it a tap is grouped but not decoded.
       */
      schema?: string;
    }
  | { kind: "coreReady"; coreId: number }
  | { kind: "coreError"; coreId: number; error: string }
  | { kind: "fatalError"; error: string }
  | { kind: "frameError"; coreId: number; error: string }
  | { kind: "disposeError"; error: string }
  | { kind: "frame"; coreId: number; bytes: Uint8Array }
  | { kind: "disconnectSessionResponse"; requestId: number; ok: true }
  | {
      kind: "disconnectSessionResponse";
      requestId: number;
      ok: false;
      error: string;
    }
  /**
   * Shared reply for the requests that settle as a bare success or a failure
   * reason, such as `activateStoredSession`, `resetSessionState` and
   * `clearProductState`.
   */
  | { kind: "sessionActivationResponse"; requestId: number; ok: true }
  | {
      kind: "sessionActivationResponse";
      requestId: number;
      ok: false;
      error: string;
    }
  | {
      kind: "permissionAuthorizationStatusResponse";
      requestId: number;
      ok: true;
      status: PermissionAuthorizationStatus;
    }
  | {
      kind: "permissionAuthorizationStatusResponse";
      requestId: number;
      ok: false;
      error: string;
    }
  | {
      kind: "permissionAuthorizationStatusesResponse";
      requestId: number;
      ok: true;
      statuses: PermissionAuthorizationStatus[];
    }
  | {
      kind: "permissionAuthorizationStatusesResponse";
      requestId: number;
      ok: false;
      error: string;
    }
  | {
      kind: "setPermissionAuthorizationStatusResponse";
      requestId: number;
      ok: true;
    }
  | {
      kind: "setPermissionAuthorizationStatusResponse";
      requestId: number;
      ok: false;
      error: string;
    }
  | {
      kind: "sessionChatIdentityKeyResponse";
      requestId: number;
      ok: true;
      key: Uint8Array | undefined;
    }
  | {
      kind: "sessionChatIdentityKeyResponse";
      requestId: number;
      ok: false;
      error: string;
    }
  | {
      kind: "contactHandlesResponse";
      requestId: number;
      ok: true;
      /** One 32-byte handle per account asked, packed; absent without a session. */
      handles: Uint8Array | undefined;
    }
  | {
      kind: "contactHandlesResponse";
      requestId: number;
      ok: false;
      error: string;
    }
  | {
      kind: "claimNotificationAccountResponse";
      requestId: number;
      ok: true;
      claim: NotificationClaim;
    }
  | {
      kind: "claimNotificationAccountResponse";
      requestId: number;
      ok: false;
      error: string;
    }
  | {
      kind: "claimProductStatementAccountResponse";
      requestId: number;
      ok: true;
      claim: StatementAccountClaim;
    }
  | {
      kind: "claimProductStatementAccountResponse";
      requestId: number;
      ok: false;
      error: string;
    }
  | {
      kind: "backupResponse";
      requestId: number;
      ok: true;
      result: BackupResult;
    }
  | { kind: "backupResponse"; requestId: number; ok: false; error: string }
  | {
      kind: "fieldKeyBindingResponse";
      requestId: number;
      ok: true;
      result: FieldKeyBindingResult;
    }
  | {
      kind: "fieldKeyBindingResponse";
      requestId: number;
      ok: false;
      error: string;
    }
  | {
      kind: "deviceStatementKeyResponse";
      requestId: number;
      ok: true;
      key: Uint8Array | undefined;
    }
  | {
      kind: "deviceStatementKeyResponse";
      requestId: number;
      ok: false;
      error: string;
    }
  | {
      kind: "productSubtreePublicKeyResponse";
      requestId: number;
      ok: true;
      key: Uint8Array | undefined;
    }
  | {
      kind: "productSubtreePublicKeyResponse";
      requestId: number;
      ok: false;
      error: string;
    }
  | {
      kind: "deviceEncryptionKeyResponse";
      requestId: number;
      ok: true;
      key: Uint8Array | undefined;
    }
  | {
      kind: "deviceEncryptionKeyResponse";
      requestId: number;
      ok: false;
      error: string;
    }
  | { kind: "publishChatActionResponse"; requestId: number; ok: true }
  | {
      kind: "publishChatActionResponse";
      requestId: number;
      ok: false;
      error: string;
    }
  /**
   * Demand on one product's worker crossed zero. Posted in ledger order, so
   * the latest message for a product is its current level.
   */
  | { kind: "workerDemandChanged"; productId: ProductId; wanted: boolean }
  | {
      kind: "parseProductIdResponse";
      requestId: number;
      ok: true;
      value: ProductId;
    }
  | {
      kind: "parseProductIdResponse";
      requestId: number;
      ok: false;
      error: string;
    }
  | { kind: "publishRendererActionResponse"; requestId: number; ok: true }
  | {
      kind: "publishRendererActionResponse";
      requestId: number;
      ok: false;
      error: string;
    }
  /** One replacement tree, as a SCALE-encoded `RendererNode`. */
  | { kind: "renderItem"; renderId: number; node: Uint8Array }
  /** The product ended the render stream; no further items follow. */
  | { kind: "renderComplete"; renderId: number }
  | { kind: "renderError"; renderId: number; error: string }
  | {
      kind: "callbackRequest";
      requestId: number;
      name: CallbackName;
      args: CallbackArgs;
    }
  | {
      kind: "subscriptionStart";
      subId: number;
      name: SubscriptionName;
      payload: Uint8Array | string | null;
    }
  | { kind: "subscriptionStop"; subId: number }
  | { kind: "chainConnectStart"; connId: number; genesisHash: string }
  | { kind: "chainSend"; connId: number; request: string }
  | { kind: "chainClose"; connId: number };

/**
 * Is `url` a `ws://` URL on a loopback host? The tap forwards every frame
 * verbatim, key material included, and redacts nothing, so loopback is the whole
 * confinement story.
 *
 * `ws://` only, matching the native sink. A loopback socket has no path for TLS
 * to defend, so `wss://` would buy nothing and cost a certificate `localhost`
 * cannot get from a real CA.
 *
 * `WsDebugSink::connect` resolves the host and checks every address; this matches
 * the normalized hostname. A Worker has no resolver and needs none, since this
 * same string is handed to `new WebSocket`, so the native "validate one string,
 * dial another" gap cannot open here.
 *
 * Accepts what the native sink accepts: `localhost`, 127.0.0.0/8 and `::1`. An
 * IPv4-mapped literal is refused in both, since `Ipv6Addr::is_loopback` matches
 * only `::1`.
 */
export function isLoopbackWsUrl(url: string): boolean {
  try {
    const u = new URL(url);
    if (u.protocol !== "ws:") return false;
    const host = u.hostname.replace(/^\[|\]$/g, "").toLowerCase();
    return (
      host === "localhost" ||
      host === "::1" ||
      /^127\.\d{1,3}\.\d{1,3}\.\d{1,3}$/.test(host)
    );
  } catch {
    return false;
  }
}
