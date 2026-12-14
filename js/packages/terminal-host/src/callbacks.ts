// Copyright 2026 Parity Technologies (UK) Ltd.
// SPDX-License-Identifier: MIT

// The typed host callbacks, implemented for a terminal host: every required
// group plus the optional permission-status probe. The optional `chat`,
// `contacts`, `game`, `pocket` and `scanner` groups are deliberately absent,
// since a terminal host holds no chat lists, contacts, game reminders, cards
// or camera. Without `contacts` the core answers a contact pick
// `Unsupported`. The generated adapter (`createWasmRawCallbacks`) turns these
// into the raw SCALE surface the wasm core calls. Hand-written SCALE
// callbacks are exactly the drift this package exists to avoid.

import { ok } from "neverthrow";
import {
  encodeCoreStorageKey,
  type AuthState,
  type CoreStorageKey,
  type ExtensionVersionMap,
  type PermissionDecision,
  type RequiredHostCallbacks,
} from "@parity/truapi-host";
import type { HexString, ProductId } from "@parity/truapi";
import type { ChainEndpoints, ChainPool } from "./chain-pool.js";
import { fromHex, toHex } from "./hex.js";
import type { KeyValueStore } from "./kv.js";
import type { HostPresenter } from "./presenter.js";
import { describeReview, type ConfirmRequest } from "./reviews.js";

export interface HostCallbackDeps {
  coreStore: KeyValueStore;
  productStore: KeyValueStore;
  pool: ChainPool;
  presenter: HostPresenter;
  endpoints: ChainEndpoints;
  /** The chains built as V5 general transactions; see `TerminalHostConfig`. */
  extensionVersions: ExtensionVersionMap;
  /**
   * Awaited before every product-storage operation. The host uses it to hold
   * reads back while an identity switch is still clearing the previous
   * identity's data, so a fast product can never observe stale entries.
   */
  productStorageGate?: () => Promise<void>;
  theme: "Dark" | "Light";
  /** BCP 47 language tag served through the `locale` subscription. */
  locale: string;
  /** Optional preimage retrieval backend (P2P/IPFS). Default: always a miss. */
  lookupPreimage?: (key: Uint8Array) => Promise<Uint8Array | undefined>;
  onAuthState: (state: AuthState) => void;
  log?: (line: string) => void;
}

/**
 * Flatten a typed core-storage slot to a stable backing key. A parameterless
 * slot is its tag. A parameterized one is its tag followed by the core's own
 * encoding of the whole key, so no two parameter sets share a slot.
 */
export function coreSlot(key: CoreStorageKey): string {
  return key.value === undefined
    ? key.tag
    : `${key.tag}:${toHex(encodeCoreStorageKey(key))}`;
}

/** The prefix of every product-storage key the core builds for `productId`. */
function productStoragePrefix(productId: ProductId): string {
  const byteLength = new TextEncoder().encode(productId).length;
  return `truapi:product-storage:v1:${String(byteLength)}:${productId}:`;
}

const park = (): Promise<never> => new Promise<never>(() => {});

export function createHostCallbacks(
  deps: HostCallbackDeps,
): RequiredHostCallbacks {
  const {
    coreStore,
    productStore,
    pool,
    presenter,
    endpoints,
    extensionVersions,
    theme,
    locale,
    lookupPreimage,
    onAuthState,
    productStorageGate,
    log,
  } = deps;
  let nextNotificationId = 1;
  // Live `subscribeStorage` streams, per product-storage key. The core is
  // the only writer through this host, so the write and clear callbacks are
  // a complete change feed: no filesystem watching is needed.
  const storageWatchers = new Map<
    string,
    Set<(value: string | undefined) => void>
  >();
  const notifyStorage = (key: string, value: string | undefined): void => {
    for (const listener of [...(storageWatchers.get(key) ?? [])]) {
      listener(value);
    }
  };

  /**
   * Ask for consent that carries a lifetime. A presenter that answers only
   * yes/no cannot say "always" or "never", nor tell a refusal from a prompt
   * it could not show, so its yes covers this once and its no stores nothing.
   */
  const askPermission = async (
    request: ConfirmRequest,
  ): Promise<PermissionDecision> => {
    if (presenter.confirmPermission !== undefined) {
      return presenter.confirmPermission(request);
    }
    if (await presenter.confirm(request)) {
      return "AllowOnce";
    }
    throw new Error("permission refused on a yes/no prompt; nothing stored");
  };

  return {
    navigation: {
      // NOT the pairing affordance. Pairing arrives as `AuthState.Pairing`.
      // This is "open a URL in the system browser", which a terminal host
      // hands to the user instead of guessing at an opener.
      async navigateTo(url) {
        presenter.openUrl(url);
      },
    },

    notifications: {
      async pushNotification(notification) {
        presenter.notify(
          notification.deeplink === undefined
            ? notification.text
            : `${notification.text} (${notification.deeplink})`,
        );
        return { id: nextNotificationId++ };
      },
      async cancelNotification(id) {
        // Notifications are printed, not retained. Cancelling is idempotently
        // a no-op by contract.
        log?.(`cancelNotification(${String(id)})`);
      },
    },

    permissions: {
      devicePermission(product, request) {
        return askPermission({
          title: `Allow access to: ${request}`,
          details: [`product: ${product.productId}`],
          phoneVerifies: false,
        });
      },
      remotePermission(product, request) {
        const details = [
          `product: ${product.productId}`,
          `permission: ${JSON.stringify(request.permission)}`,
        ];
        if (request.permission.tag === "PreimageSubmit") {
          // The core signs each upload with the app's Bulletin allowance key
          // and raises no review for it. The phone sees only the allowance
          // being set up or renewed, so this answer is the user's only say
          // over what is uploaded.
          return askPermission({
            title: "Let this app publish data to the Bulletin chain",
            details,
            phoneVerifies: false,
            phoneNote:
              "Uploads are not shown on your phone: each one is signed on " +
              "this computer and goes to the chain at once. Your phone is " +
              "asked only to set up or renew this app's Bulletin allowance. " +
              "Once covers one upload; always covers every later upload from " +
              "this app.",
          });
        }
        return askPermission({
          title: "Grant a product permission",
          details,
          phoneVerifies: false,
        });
      },
    },

    features: {
      async featureSupported(request) {
        // The only feature probe today is per-chain support. This host serves
        // exactly the chains it has endpoints for.
        const supported =
          request.tag === "Chain" &&
          endpoints[request.value.genesisHash] !== undefined;
        return { supported };
      },
    },

    extrinsicVersion: {
      async transactionExtensionVersions() {
        return extensionVersions;
      },
    },

    productStorage: {
      // The core namespaces these keys itself
      // (`truapi:product-storage:v1:<len>:<productId>:<key>`). The key carries
      // NO account component, which is why the host clears this store on
      // logout (see TerminalHost).
      async read(key) {
        await productStorageGate?.();
        const hit = await productStore.get(key);
        return hit === null ? undefined : fromHex(hit);
      },
      async write(key, value) {
        await productStorageGate?.();
        const hex = toHex(value);
        await productStore.set(key, hex);
        notifyStorage(key, hex);
      },
      async clear(key) {
        await productStorageGate?.();
        await productStore.delete(key);
        notifyStorage(key, undefined);
      },
      async clearProduct(productId) {
        await productStorageGate?.();
        for (const key of await productStore.keys(
          productStoragePrefix(productId),
        )) {
          await productStore.delete(key);
          notifyStorage(key, undefined);
        }
      },
      async *subscribeStorage(key) {
        const queue: (string | undefined)[] = [];
        let wake: (() => void) | null = null;
        const listener = (value: string | undefined): void => {
          queue.push(value);
          wake?.();
          wake = null;
        };
        const listeners = storageWatchers.get(key) ?? new Set();
        storageWatchers.set(key, listeners);
        listeners.add(listener);
        try {
          await productStorageGate?.();
          const current = await productStore.get(key);
          // The store holds exactly the hex the write callback put there.
          yield ok({ value: (current ?? undefined) as HexString | undefined });
          for (;;) {
            while (queue.length > 0) {
              const next = queue.shift();
              yield ok({ value: next as HexString | undefined });
            }
            await new Promise<void>((resolve) => {
              wake = resolve;
            });
          }
        } finally {
          listeners.delete(listener);
          if (listeners.size === 0) {
            storageWatchers.delete(key);
          }
        }
      },
    },

    coreStorage: {
      async readCoreStorage(key) {
        const hit = await coreStore.get(coreSlot(key));
        return hit === null ? undefined : fromHex(hit);
      },
      async writeCoreStorage(key, value) {
        await coreStore.set(coreSlot(key), toHex(value));
      },
      async clearCoreStorage(key) {
        await coreStore.delete(coreSlot(key));
      },
    },

    chain: {
      connect(genesisHash) {
        return pool.connect(genesisHash);
      },
    },

    auth: {
      authStateChanged(state) {
        onAuthState(state);
      },
    },

    userConfirmation: {
      confirmUserAction(review) {
        return presenter.confirm(describeReview(review, { endpoints }));
      },
      // Identity and account disclosures whose consent has a lifetime. Same
      // prompt content as the one-shot path, different answer shape.
      confirmPermission(review) {
        return askPermission(describeReview(review, { endpoints }));
      },
    },

    theme: {
      async *subscribeTheme() {
        yield ok({ name: { tag: "Default" as const }, variant: theme });
        // A terminal theme never changes mid-run. Park forever so the core's
        // subscription stays open instead of seeing an immediate
        // end-of-stream.
        await park();
      },
    },

    locale: {
      async *subscribeLocale() {
        yield ok({ languageTag: locale });
        // Same contract as `theme`: emit once, then keep the stream open.
        await park();
      },
    },

    permissionStatus: {
      async devicePermissionStatus() {
        // Status probe only, must not prompt. A terminal process has no OS
        // device-permission model to report on, so every capability is
        // NotApplicable here. Actual grants still go through the prompting
        // `permissions` group above.
        return "NotApplicable";
      },
    },

    preimage: {
      async *lookupPreimage(key) {
        let value: Uint8Array | undefined;
        try {
          value = await lookupPreimage?.(key);
        } catch (error) {
          log?.(
            `lookupPreimage(${toHex(key).slice(0, 18)}…) failed: ${String(error)}`,
          );
          value = undefined;
        }
        yield ok(value);
        // Same contract as `theme`: emit once, then keep the stream open.
        await park();
      },
    },
  };
}
