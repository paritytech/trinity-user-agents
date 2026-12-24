import { readFileSync } from "node:fs";

import type { RequiredHostCallbacks } from "./generated/host-callbacks.js";
import { CoreStorageKey } from "./generated/host-callbacks.js";
import type { BundledStack } from "./runtime.js";
import {
  unavailableHopProvider,
  unavailableNativeChatFilesHost,
} from "./adapter-support.js";
import { localizeTimestamps } from "./locale.js";

/** `HostCallbacks` with every optional member required, for exhaustive test fixtures. */
export type CompleteHostCallbacks = RequiredHostCallbacks;

type HostCallbackOverrides = {
  [K in keyof RequiredHostCallbacks]?: K extends "coinageWallet" | "media"
    ? RequiredHostCallbacks[K]
    : Partial<RequiredHostCallbacks[K]>;
};

/** In-memory core storage and default host callbacks with per-test overrides. */
export function makeHostCallbacks(
  overrides: HostCallbackOverrides = {},
): CompleteHostCallbacks {
  const coreValues = new Map<string, Uint8Array>();
  const storageChanges: CoreStorageKey[] = [];
  const storageKey = (key: CoreStorageKey): string =>
    CoreStorageKey.enc(key).toString();
  const defaults: CompleteHostCallbacks = {
    navigation: { navigateTo: async () => {} },
    notifications: {
      pushNotification: async () => ({ id: 0 }),
      cancelNotification: async () => {},
      receiverAuthority: async () => undefined,
      receiverConsent: async () => {
        throw new Error("background receiving unsupported");
      },
      receiverChanged: async () => {
        throw new Error("background receiving unsupported");
      },
      receiverCommand: async () => undefined,
      activationEvents: async () => {
        throw new Error("notification activation is unsupported");
      },
      acknowledgeActivation: async () => {
        throw new Error("notification activation is unsupported");
      },
    },
    permissions: {
      devicePermission: async () => "Deny",
      remotePermission: async () => "Deny",
    },
    features: {
      featureSupported: async () => ({ supported: false }),
    },
    extrinsicVersion: {
      transactionExtensionVersions: async () => ({ chains: [] }),
    },
    productStorage: {
      read: async () => undefined,
      write: async () => {},
      clear: async () => {},
      keys: async () => [],
      clearProduct: async () => {},
      async *subscribeStorage() {},
    },
    coreStorage: {
      readCoreStorage: async (key) => coreValues.get(storageKey(key))?.slice(),
      writeCoreStorage: async (key, value) => {
        coreValues.set(storageKey(key), value.slice());
      },
      clearCoreStorage: async (key) => {
        coreValues.delete(storageKey(key));
      },
      compareExchangeCoreStorage: async (
        key,
        expected,
        replacement,
        notifyOnSuccess,
      ) => {
        const slot = storageKey(key);
        const current = coreValues.get(slot);
        if (
          current === undefined
            ? expected !== undefined
            : expected === undefined ||
              current.length !== expected.length ||
              current.some((byte, index) => byte !== expected[index])
        ) {
          return false;
        }
        coreValues.set(slot, replacement.slice());
        if (notifyOnSuccess) {
          (
            overrides.coreStorage?.coreStorageChanged ??
            defaults.coreStorage.coreStorageChanged
          )(key);
        }
        return true;
      },
      coreStorageChanged: (key) => {
        storageChanges.push(key);
      },
    },
    auth: { authStateChanged: () => {} },
    userConfirmation: {
      confirmUserAction: async () => false,
      confirmPermission: async () => "Deny",
    },
    preimage: {
      async *lookupPreimage() {},
    },
    theme: { async *subscribeTheme() {} },
    locale: { async *subscribeLocale() {}, localizeTimestamps },
    chain: {
      connect: async () => ({
        send() {},
        async *responses() {},
        close() {},
      }),
    },
  };

  return {
    navigation: { ...defaults.navigation, ...overrides.navigation },
    notifications: {
      ...defaults.notifications,
      ...overrides.notifications,
    },
    permissions: {
      ...defaults.permissions,
      ...overrides.permissions,
    },
    features: { ...defaults.features, ...overrides.features },
    extrinsicVersion: {
      ...defaults.extrinsicVersion,
      ...overrides.extrinsicVersion,
    },
    productStorage: {
      ...defaults.productStorage,
      ...overrides.productStorage,
    },
    coreStorage: {
      ...defaults.coreStorage,
      ...overrides.coreStorage,
    },
    auth: { ...defaults.auth, ...overrides.auth },
    userConfirmation: {
      ...defaults.userConfirmation,
      ...overrides.userConfirmation,
    },
    preimage: { ...defaults.preimage, ...overrides.preimage },
    theme: { ...defaults.theme, ...overrides.theme },
    locale: { ...defaults.locale, ...overrides.locale },
    chain: { ...defaults.chain, ...overrides.chain },
    ...(overrides.hop
      ? { hop: { ...unavailableHopProvider, ...overrides.hop } }
      : {}),
    ...(overrides.coinageWallet === undefined
      ? {}
      : { coinageWallet: overrides.coinageWallet }),
    ...(overrides.nativeChatFiles
      ? {
          nativeChatFiles: {
            ...unavailableNativeChatFilesHost,
            ...overrides.nativeChatFiles,
          },
        }
      : {}),
    ...(overrides.media === undefined ? {} : { media: overrides.media }),
    // Chat is an optional capability: only fixtures that ask for it get the
    // group, so the default fixture is a host that does not serve chat.
    ...(overrides.chat
      ? {
          chat: {
            createChatRoom: async () => "New" as const,
            registerChatBot: async () => ({ status: "New" as const }),
            postChatMessage: async () => ({ messageId: "message" }),
            setChatRoomFooter: async () => {},
            async *subscribeChatRooms() {},
            // No room exists until a fixture overrides this.
            chatRoom: async () => ({ tag: "Unknown" }),
            setChatRoomMetadata: async () => "Applied",
            setChatRoomPreview: async () => "Applied",
            deleteChatRoom: async () => "Applied",
            updateChatFeed: async () => ({ tag: "Applied" }),
            ...overrides.chat,
          },
        }
      : {}),
    // Same for the OS permission-status capability: a host that omits it
    // leaves device grants resolving from stored state alone.
    ...(overrides.permissionStatus
      ? {
          permissionStatus: {
            devicePermissionStatus: async () => "NotApplicable" as const,
            ...overrides.permissionStatus,
          },
        }
      : {}),
    // And for Pocket: the default fixture is a host that keeps no card
    // collection, so Pocket calls are answered `Unsupported`.
    ...(overrides.pocket
      ? {
          pocket: {
            async *subscribePocketCards() {},
            removePocketCard: async () => {},
            ...overrides.pocket,
          },
        }
      : {}),
    // And for profiles: the default fixture is a host that renders none, so
    // Profile calls are answered `Unsupported`.
    ...(overrides.profile
      ? {
          profile: {
            presentProfile: async () => {},
            presentContactProfile: async () => {},
            placeContactAvatars: async () => {},
            ...overrides.profile,
          },
        }
      : {}),
    // An unavailable authenticated search must not look like an empty result.
    ...(overrides.identityBackend
      ? {
          identityBackend: {
            identityUsernameCandidates: async (): Promise<Uint8Array[]> => {
              throw new Error("identity backend unavailable");
            },
            ...overrides.identityBackend,
          },
        }
      : {}),
    // And for Game: the default fixture is a host that holds no reminders,
    // so Game calls are answered `Unsupported`.
    ...(overrides.game
      ? {
          game: {
            scheduleGameReminder: async () => ({
              alarm: "NotAsked",
              notifications: "NotAsked",
              calendar: "NotAsked",
            }),
            cancelGameReminder: async () => {},
            ...overrides.game,
          },
        }
      : {}),
    // And for the scanner: the default fixture is a host with no viewfinder,
    // so scans are answered `Unsupported`, as on a web host.
    ...(overrides.scanner
      ? {
          scanner: {
            scanCode: async () => ({ tag: "Dismissed" as const }),
            ...overrides.scanner,
          },
        }
      : {}),
  };
}

/** Resolve after the current microtask/immediate queue, letting pending async work run. */
export function settle(): Promise<void> {
  return new Promise<void>((resolve) => setImmediate(resolve));
}

/**
 * The stack the preview build bundles: its config and the signed copy the
 * config names, in the repository's `stacks/`.
 */
export function bundledTestStack(): BundledStack {
  const stacks = new URL("../../../../stacks/", import.meta.url);
  const config = readFileSync(new URL("preview.build.json", stacks));
  const { name } = JSON.parse(config.toString("utf8")) as { name: string };
  return {
    config: new Uint8Array(config),
    descriptor: new Uint8Array(readFileSync(new URL(`${name}.json`, stacks))),
  };
}
