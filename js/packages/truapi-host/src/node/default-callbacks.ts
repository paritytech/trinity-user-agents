// Host callbacks for a pairing host with no screen, such as a CLI. The host
// passes what only it can provide, including how the user answers reviews;
// every other capability gets a fixed answer.

import { ok } from "neverthrow";

import type { GenericError, Result } from "@parity/truapi";

import type {
  AuthPresenter,
  ChainProvider,
  CoreStorage,
  ExtrinsicVersionHost,
  Permissions,
  ProductStorage,
  RequiredHostCallbacks,
  UserConfirmation,
} from "../generated/host-callbacks.js";
import { localizeTimestamps } from "../locale.js";

/** What a headless pairing host must provide itself. */
export interface HeadlessHostOptions {
  /** Persists the core's own state: the paired session, keys, allowances. */
  coreStorage: CoreStorage;
  /** Opens a JSON-RPC connection to the chain with a given genesis hash. */
  chain: ChainProvider;
  /** Receives auth state changes, including the pairing deeplink to show. */
  auth: Required<AuthPresenter>;
  /** Backs the product's `localStorage`. */
  productStorage: ProductStorage;
  /** Genesis hashes of the chains `chain.connect` can reach. */
  servedChains: string[];
  /**
   * The user's answer to reviews: `getAccount` asks to disclose the product
   * subtree, `signRaw` to sign. A CLI asks at its prompt.
   */
  userConfirmation: Required<UserConfirmation>;
  /** The user's answer to permissions, such as `ChainSubmit` before signing. */
  permissions: Permissions;
  /**
   * The chains the host builds V5 transactions for. Without it every chain
   * builds V4.
   */
  extrinsicVersion?: Required<ExtrinsicVersionHost>;
}

const unsupported = (capability: string) =>
  new Error(`${capability} is not available on a headless host`);

/**
 * A stream that emits `value` once and then stays open until the consumer
 * closes it, for state that never changes on a headless host.
 */
function unchangingStream<T>(value: T): AsyncIterable<Result<T, GenericError>> {
  return {
    [Symbol.asyncIterator]() {
      let emitted = false;
      let closed = false;
      const waiting: (() => void)[] = [];
      const done = { value: undefined, done: true } as const;
      return {
        next() {
          if (closed) return Promise.resolve(done);
          if (!emitted) {
            emitted = true;
            return Promise.resolve({
              value: ok<T, GenericError>(value),
              done: false,
            });
          }
          return new Promise((resolve) => waiting.push(() => resolve(done)));
        },
        return() {
          closed = true;
          for (const wake of waiting.splice(0)) wake();
          return Promise.resolve(done);
        },
      };
    },
  };
}

/** Fill in every capability a headless pairing host does not own. */
export function createHeadlessHostCallbacks(
  host: HeadlessHostOptions,
): RequiredHostCallbacks {
  const supportedGenesis = new Set(
    host.servedChains.map((genesisHash) => genesisHash.toLowerCase()),
  );
  let nextOperationId = 0;

  return {
    coreStorage: host.coreStorage,
    chain: host.chain,
    auth: host.auth,
    productStorage: host.productStorage,
    userConfirmation: host.userConfirmation,
    permissions: host.permissions,
    features: {
      async featureSupported(request) {
        return {
          supported:
            request.tag === "Chain" &&
            supportedGenesis.has(request.value.genesisHash.toLowerCase()),
        };
      },
    },
    navigation: {
      async navigateTo() {
        throw unsupported("Navigation");
      },
    },
    notifications: {
      async pushNotification() {
        throw unsupported("Push notifications");
      },
      async cancelNotification() {},
      // `undefined` advertises that this host does not receive in the background.
      async receiverAuthority() {
        return undefined;
      },
      async receiverConsent() {
        throw unsupported("Background receiving");
      },
      async receiverChanged() {
        throw unsupported("Background receiving");
      },
      async receiverCommand() {
        return undefined;
      },
      async activationEvents() {
        throw unsupported("Notification activation");
      },
      async acknowledgeActivation() {
        throw unsupported("Notification activation");
      },
    },
    productOperations: {
      async beginOperation() {
        return { id: nextOperationId++ };
      },
      async endOperation() {},
    },
    extrinsicVersion: host.extrinsicVersion ?? {
      async transactionExtensionVersions() {
        return { chains: [] };
      },
    },
    theme: {
      subscribeTheme() {
        return unchangingStream({ name: { tag: "Default" }, variant: "Dark" });
      },
    },
    locale: {
      subscribeLocale() {
        return unchangingStream({
          languageTag: Intl.DateTimeFormat().resolvedOptions().locale,
        });
      },
      localizeTimestamps,
    },
    preimage: {
      lookupPreimage() {
        return unchangingStream<Uint8Array | undefined>(undefined);
      },
    },
  };
}
