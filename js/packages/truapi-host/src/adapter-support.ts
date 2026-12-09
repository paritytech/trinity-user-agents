// Hand-written runtime support for the generated `createWasmRawCallbacks`
// adapter (`./generated/host-callbacks-adapter.ts`). The adapter is mechanical
// (decode params, call the typed host callback, read the result); the pieces
// here are the genuinely bespoke runtime plumbing it leans on: stream driving
// and the chain-connection handle.

import { type GenericError, type Result } from "@parity/truapi";
import { hexToBytes } from "@parity/truapi/scale";

import { errorMessage } from "./error.js";
import type { ChainConnect, ChainConnection, HopConnect } from "./runtime.js";
import type {
  ChainProvider,
  CoinageWalletHost,
  ContactsPlatform,
  HopProvider,
  JsonRpcConnection,
  NativeChatFilesHost,
  Notifications,
  ProfilePlatform,
} from "./generated/host-callbacks.js";

/** Missing Contacts UI is unsupported, not a confirmed empty result. */
export function contactsHostAdapter(
  host: ContactsPlatform | undefined,
): Required<ContactsPlatform> | undefined {
  if (host === undefined) return undefined;
  if (
    typeof host.pickContact === "function" &&
    typeof host.contactUsernames === "function" &&
    typeof host.pickContacts === "function" &&
    typeof host.placeContactLabels === "function"
  )
    return host as Required<ContactsPlatform>;
  return {
    contacts: (lookup) => host.contacts(lookup),
    pickContact: (product) =>
      host.pickContact?.(product) ?? Promise.resolve({ tag: "Unsupported" }),
    contactUsernames: (product) =>
      host.contactUsernames?.(product) ??
      Promise.resolve({ tag: "Unsupported" }),
    pickContacts: (product, selection) =>
      host.pickContacts?.(product, selection) ??
      Promise.resolve({ tag: "Unsupported" }),
    placeContactLabels: (product, placed) =>
      host.placeContactLabels?.(product, placed) ?? Promise.resolve(false),
  };
}

type WireResult<T, E> =
  | { success: true; value: T }
  | { success: false; value: E };

type StreamResult<T, E> = Result<T, E> | WireResult<T, E>;

type MaybeAsyncIterable<T> = AsyncIterable<T> | Iterable<T>;

/**
 * Normalize both generated `Result<T, GenericError>` values and the plain
 * `{ success, value }` envelope used by some JS fixtures into a raw item.
 */
function unwrapStreamResult<T>(item: StreamResult<T, GenericError>): T {
  if ("success" in item) {
    if (item.success === false) {
      throw new Error(item.value.reason);
    }
    return item.value;
  }
  if (item.isErr()) {
    throw new Error(item.error.reason);
  }
  return item.value;
}

/**
 * Accept sync and async host streams behind one async-iterator interface.
 * Host callbacks often use async iterables in production, while tests can use
 * small synchronous fixtures without a custom wrapper.
 */
function toAsyncIterator<T>(stream: MaybeAsyncIterable<T>): AsyncIterator<T> {
  const asyncIterable = stream as AsyncIterable<T>;
  if (typeof asyncIterable[Symbol.asyncIterator] === "function") {
    return asyncIterable[Symbol.asyncIterator]();
  }
  const iterator = (stream as Iterable<T>)[Symbol.iterator]();
  const asyncIterator: AsyncIterator<T> = {
    next: async () => iterator.next(),
  };
  if (iterator.return) {
    asyncIterator.return = async () => iterator.return!();
  }
  return asyncIterator;
}

/**
 * Drain an async iterator into a sink until disposed. This is used for
 * callback streams where the Rust core owns cancellation but JS owns the
 * iterator and any transport cleanup behind `return()`.
 */
function pumpIterator<T>(
  iterator: AsyncIterator<T>,
  onItem: (value: T) => void,
  label: string,
  onError?: (error: GenericError) => void,
  onComplete?: () => void,
  privateMedia = false,
): () => void {
  let stopped = false;
  const close = (): void => {
    if (stopped) return;
    stopped = true;
    try {
      void Promise.resolve(iterator.return?.()).catch(() => {
        if (!privateMedia)
          console.error(`[truapi host callbacks] ${label} cleanup failed`);
      });
    } catch {
      if (!privateMedia)
        console.error(`[truapi host callbacks] ${label} cleanup failed`);
    }
  };
  void (async () => {
    try {
      while (!stopped) {
        const next = await iterator.next();
        if (stopped) return;
        if (next.done) {
          if (privateMedia) onError?.({ reason: "media backend failure" });
          return;
        }
        onItem(next.value);
      }
    } catch (err) {
      if (stopped) return;
      if (!privateMedia)
        console.error(`[truapi host callbacks] ${label} failed`);
      const reason = privateMedia
        ? errorMessage(err) === "media event overflow"
          ? "media event overflow"
          : "media backend failure"
        : errorMessage(err);
      onError?.({ reason });
    } finally {
      if (!stopped) {
        try {
          onComplete?.();
        } finally {
          close();
        }
      }
    }
  })();
  return close;
}

/**
 * Drive a typed host stream of `Result` items into the core's `sendItem`
 * sink, unwrapping each `Result` (or throwing on its error). Returns a
 * disposer that stops iteration.
 */
export function driveResultStream<T>(
  stream: MaybeAsyncIterable<StreamResult<T, GenericError>>,
  sendItem: (value: T) => void,
  sendError: (error: GenericError) => void,
  privateMedia = false,
): () => void {
  return pumpIterator(
    toAsyncIterator(stream),
    (value) => sendItem(unwrapStreamResult(value)),
    "subscription",
    sendError,
    undefined,
    privateMedia,
  );
}

/**
 * Bridge the typed `ChainProvider.connect` callback onto the raw
 * `chainConnect` the WASM core invokes: decode the genesis hash, pump the
 * connection's `responses()` stream into `onResponse`, and expose
 * `send`/`close`.
 */
export function chainConnectAdapter(
  host: Pick<ChainProvider, "connect">,
): ChainConnect {
  return async (genesisHash, onResponse, onClosed) =>
    rpcConnectionAdapter(
      await host.connect(hexToBytes(genesisHash)),
      onResponse,
      onClosed,
    );
}

/** A missing HOP embedding is unavailable, never a successful no-op socket. */
export const unavailableHopProvider: Required<HopProvider> = {
  async allowedHopEndpoints() {
    return [];
  },
  async connectHop() {
    throw new Error("HOP provider is unavailable");
  },
};

/** A basic delivery host is not a background receiver or activation owner. */
export function notificationsHostAdapter(host: Notifications): Required<Notifications> {
  const unsupportedReceiving = async () => {
    throw new Error("background receiving unsupported");
  };
  const unsupportedActivation = async () => {
    throw new Error("notification activation is unsupported");
  };
  return {
    pushNotification: (notification) => host.pushNotification(notification),
    cancelNotification: async (id) => host.cancelNotification?.(id),
    receiverAuthority: async (productId) => host.receiverAuthority?.(productId),
    receiverConsent: (authority, watches) =>
      host.receiverConsent?.(authority, watches) ?? unsupportedReceiving(),
    receiverChanged: () => host.receiverChanged?.() ?? unsupportedReceiving(),
    receiverCommand: async (productId, action, payload) =>
      host.receiverCommand?.(productId, action, payload),
    activationEvents: () => host.activationEvents?.() ?? unsupportedActivation(),
    acknowledgeActivation: (request) =>
      host.acknowledgeActivation?.(request) ?? unsupportedActivation(),
  };
}

/** Native exceptions may contain bearer material; preserve only typed failure values. */
export function coinageWalletHostAdapter(
  host: Required<CoinageWalletHost> | undefined,
): Required<CoinageWalletHost> | undefined {
  if (host === undefined) return undefined;
  let nativeCoinage: Required<CoinageWalletHost>["nativeCoinage"];
  try {
    nativeCoinage = host.nativeCoinage.bind(host);
  } catch {
    throw new Error("Native Coinage wallet callback is unavailable");
  }
  return {
    async nativeCoinage(request) {
      try {
        return await nativeCoinage(request);
      } catch {
        throw new Error("Native Coinage wallet operation failed");
      }
    },
  };
}

/**
 * Older hosts can present a shared reference through `presentProfile`. Empty
 * feedback needs the contact callback. Missing avatar placement draws nothing,
 * like the Rust default; resolving does not promise that an avatar was drawn.
 */
export function profileHostAdapter(
  host: ProfilePlatform | undefined,
): Required<ProfilePlatform> | undefined {
  if (host === undefined) return undefined;
  if (
    typeof host.presentContactProfile === "function" &&
    typeof host.placeContactAvatars === "function"
  )
    return host as Required<ProfilePlatform>;
  return {
    presentProfile: (product, request) => host.presentProfile(product, request),
    presentContactProfile: (product, presented) => {
      if (typeof host.presentContactProfile === "function")
        return host.presentContactProfile(product, presented);
      if (presented.shared === undefined)
        return Promise.reject(
          new Error("Contact profile feedback is unavailable"),
        );
      return host.presentProfile(product, {
        reference: presented.shared.reference,
      });
    },
    placeContactAvatars: (product, placed) =>
      typeof host.placeContactAvatars === "function"
        ? host.placeContactAvatars(product, placed)
        : Promise.resolve(),
  };
}

/** Optional SDK embeddings must fail closed, never invent successful file handles. */
export const unavailableNativeChatFilesHost: Required<NativeChatFilesHost> = {
  async pickChatFiles() {
    throw new Error("Native Chat files are unavailable");
  },
  async readChatFile() {
    throw new Error("Native Chat files are unavailable");
  },
  async releaseChatFile() {
    throw new Error("Native Chat files are unavailable");
  },
  async beginChatFileExport() {
    throw new Error("Native Chat files are unavailable");
  },
  async writeChatFileExport() {
    throw new Error("Native Chat files are unavailable");
  },
  async finishChatFileExport() {
    throw new Error("Native Chat files are unavailable");
  },
  async cancelChatFileExport() {
    throw new Error("Native Chat files are unavailable");
  },
};

export function hopConnectAdapter(host: Required<HopProvider>): HopConnect {
  return async (genesisHash, endpoint, onResponse, onClosed) => {
    const genesis = hexToBytes(genesisHash);
    const allowed = await host.allowedHopEndpoints(genesis);
    // Check the original string, never a normalized URL against the allowlist.
    if (
      !allowed.includes(endpoint) ||
      !endpoint.startsWith("wss://") ||
      /[\s\u0000-\u001f\u007f-\u009f#\\]/u.test(endpoint) ||
      endpoint.slice(6).split(/[/?]/u, 1)[0]!.includes("@")
    ) {
      throw new Error("HOP endpoint is not an allowed secure WebSocket URL");
    }
    const url = new URL(endpoint);
    if (!url.hostname || url.username || url.password || url.hash) {
      throw new Error("HOP endpoint is not an allowed secure WebSocket URL");
    }
    return rpcConnectionAdapter(
      await host.connectHop(genesis, endpoint),
      onResponse,
      onClosed,
    );
  };
}

/** Chain and HOP share response pumping and exactly-once transport cleanup. */
function rpcConnectionAdapter(
  connection: JsonRpcConnection,
  onResponse: (json: string) => void,
  onClosed?: () => void,
): ChainConnection {
  let closed = false;
  let stopResponses: (() => void) | undefined;
  const close = (notify: boolean): void => {
    if (closed) return;
    closed = true;
    stopResponses?.();
    try {
      connection.close();
    } finally {
      if (notify) onClosed?.();
    }
  };
  try {
    stopResponses = pumpIterator(
      connection.responses()[Symbol.asyncIterator](),
      onResponse,
      "JSON-RPC responses",
      undefined,
      () => {
        try {
          close(true);
        } catch {
          console.error("[truapi host callbacks] JSON-RPC close failed");
        }
      },
    );
    // A synchronous iterator failure can close before pumpIterator returns.
    if (closed) stopResponses();
  } catch (err) {
    close(false);
    throw err;
  }
  return {
    send(request) {
      if (closed) throw new Error("JSON-RPC connection is closed");
      try {
        connection.send(request);
      } catch (err) {
        close(true);
        throw err;
      }
    },
    close: () => close(false),
  };
}
