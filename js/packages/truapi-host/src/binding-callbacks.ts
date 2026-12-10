import type {
  GenericError,
  HostChatListSubscribeItem,
  HostLocalStorageChangeItem,
  HostPocketListSubscribeItem,
  ProductId,
} from "@parity/truapi";
import { bytesToHex, hexToBytes } from "@parity/truapi/scale";
import { errorMessage, notifyHost } from "./error.js";
import { createBindingConverters } from "./generated/binding-converters.js";
import type { HostCallbackBridge } from "./generated/host-callbacks-adapter.js";
import { CoreStorageKey } from "./generated/host-callbacks.js";
import type { ChainConnection } from "./runtime.js";
import type * as Native from "./wasm/web/truapi.js";

type BindingModule = Parameters<typeof createBindingConverters>[0] &
  Pick<
    typeof Native,
    | "HostEvents"
    | "HostRejection"
    | "HostNavigateToError"
    | "HostLocalStorageReadError"
    | "HostChatCreateRoomError"
    | "HostPocketRemoveCardError"
    | "ExpandedCardCoverOutcome"
    | "ExpandedCardTurnOutcome"
    | "DevicePermissionStatus"
    | "WorkerTransition"
  >;

export interface HostCallbackHooks {
  stack?: Native.NativeStackCallbacks;
  stackFetch?: boolean;
  onCoreLog?: Native.HostCallbacks["onCoreLog"];
  onCoreEvent?: Native.HostCallbacks["onCoreEvent"];
  requestWorkerTransition?(
    productId: ProductId,
    transition: "Start" | "Stop",
  ): void;
  workerCrashing?(productId: ProductId, crashes: number): void;
  devicePaired?: Native.HostCallbacks["devicePaired"];
}

type Subscribe<T> = (
  onItem: (item: T) => void,
  onError: (error: GenericError) => void,
) => (() => void) | void;

function reason(error: unknown): string {
  if (typeof error === "object" && error !== null && "value" in error)
    return reason(error.value);
  if (
    typeof error === "object" &&
    error !== null &&
    "reason" in error &&
    typeof error.reason === "string"
  )
    return error.reason;
  return errorMessage(error);
}

function tagged(error: unknown, tag: string): boolean {
  return (
    typeof error === "object" &&
    error !== null &&
    "tag" in error &&
    error.tag === tag
  );
}

export async function createHostCallbackAdapter(
  bindings: BindingModule,
  bridge: HostCallbackBridge,
  hooks: HostCallbackHooks = {},
) {
  const convert = createBindingConverters(bindings);
  const events = new bindings.HostEvents();
  const disposers = new Set<() => void>();
  const connections = new Map<number, ChainConnection>();
  let connectionId = 0;
  let disposed = false;
  const rejection = (error: unknown) =>
    new bindings.HostRejection.Rejected({ reason: reason(error) });
  const storageError = (error: unknown) =>
    tagged(error, "Full")
      ? new bindings.HostLocalStorageReadError.Full()
      : new bindings.HostLocalStorageReadError.Unknown({
          reason: reason(error),
        });
  async function attempt<T>(
    operation: () => T | Promise<T>,
    failure: (error: unknown) => unknown = rejection,
  ): Promise<T> {
    try {
      return await operation();
    } catch (error) {
      throw failure(error);
    }
  }
  function own<T>(
    start: Subscribe<T>,
    onItem: (value: T) => void,
    onError: (error: GenericError) => void,
    release: () => void = () => {},
  ) {
    let stopped = false;
    let stop: (() => void) | void;
    const cancel = () => {
      if (stopped) return;
      stopped = true;
      disposers.delete(cancel);
      try {
        try {
          stop?.();
        } finally {
          release();
        }
      } catch (error) {
        throw rejection(error);
      }
    };
    disposers.add(cancel);
    try {
      stop = start(
        (value) => {
          if (!stopped && !disposed) onItem(value);
        },
        (error) => {
          if (!stopped && !disposed) onError(error);
        },
      );
      if (stopped) stop?.();
    } catch (error) {
      cancel();
      throw rejection(error);
    }
    return {
      cancel() {
        try {
          cancel();
        } catch (error) {
          throw rejection(error);
        }
      },
    };
  }
  function first<T>(start: Subscribe<T>, signal?: AbortSignal): Promise<T> {
    return new Promise((resolve, reject) => {
      if (signal?.aborted) {
        reject(signal.reason);
        return;
      }
      let subscription: { cancel(): void } | undefined;
      let settled = false;
      const abort = () => {
        reject(signal?.reason);
        subscription?.cancel();
      };
      subscription = own(
        start,
        (value) => {
          settled = true;
          signal?.removeEventListener("abort", abort);
          resolve(value);
          subscription?.cancel();
        },
        (error) => {
          settled = true;
          signal?.removeEventListener("abort", abort);
          reject(rejection(error));
          subscription?.cancel();
        },
      );
      if (settled) subscription.cancel();
      else signal?.addEventListener("abort", abort, { once: true });
    });
  }
  async function snapshot<T>(
    start: Subscribe<T>,
    update: (value: T) => void,
    reportError: (error: GenericError) => void,
  ) {
    let current: { value: T } | undefined;
    let failure: GenericError | undefined;
    await new Promise<void>((resolve, reject) => {
      own(
        start,
        (value) => {
          current = { value };
          update(value);
          resolve();
        },
        (error) => {
          failure = error;
          reportError(error);
          reject(rejection(error));
        },
      );
    });
    return () => {
      if (failure) throw rejection(failure);
      if (!current)
        throw rejection("The host subscription has no current value");
      return current.value;
    };
  }
  function dispose() {
    if (disposed) return;
    disposed = true;
    const failures: unknown[] = [];
    for (const cancel of [...disposers]) {
      try {
        cancel();
      } catch (error) {
        failures.push(error);
      }
    }
    for (const connection of connections.values()) {
      try {
        connection.close();
      } catch (error) {
        failures.push(error);
      }
    }
    connections.clear();
    events.uniffiDestroy();
    if (failures.length)
      throw new AggregateError(failures, "Host callback cleanup failed");
  }
  const product = (config: Native.ProductExecutionConfig) => ({
    productId: config.productId,
    executionKind: convert.fromExecutableKind(config.executionKind),
  });
  let theme: () => Native.HostThemeSubscribeItem;
  let locale: () => Native.HostLocaleSubscribeItem;
  try {
    const [themeValue, localeValue] = await Promise.all([
      snapshot(
        bridge.subscribeTheme,
        (value) =>
          events.notifyThemeChanged(convert.toHostThemeSubscribeItem(value)),
        (error) => events.notifyThemeError(rejection(error)),
      ),
      snapshot(
        bridge.subscribeLocale,
        (value) =>
          events.notifyLocaleChanged(convert.toHostLocaleSubscribeItem(value)),
        (error) => events.notifyLocaleError(rejection(error)),
      ),
    ]);
    theme = () => convert.toHostThemeSubscribeItem(themeValue());
    locale = () => convert.toHostLocaleSubscribeItem(localeValue());
  } catch (error) {
    dispose();
    throw error;
  }
  const callbacks: Native.HostCallbacks = {
    onCoreLog: (marker, detail) =>
      notifyHost(() => hooks.onCoreLog?.(marker, detail)),
    onCoreEvent: (marker, attributes) =>
      notifyHost(() => hooks.onCoreEvent?.(marker, attributes)),
    navigateTo: (url) =>
      attempt(
        () => bridge.navigateTo(url),
        (error) =>
          tagged(error, "PermissionDenied")
            ? new bindings.HostNavigateToError.PermissionDenied()
            : new bindings.HostNavigateToError.Unknown({
                reason: reason(error),
              }),
      ),
    pushNotification: (request) =>
      attempt(
        async () =>
          (
            await bridge.pushNotification(
              convert.fromHostPushNotificationRequest(request),
            )
          ).id,
      ),
    cancelNotification: (id) => attempt(() => bridge.cancelNotification(id)),
    devicePermission: (config, request) =>
      attempt(async () =>
        convert.toPermissionDecision(
          await bridge.devicePermission(
            product(config),
            convert.fromHostDevicePermissionRequest(request),
          ),
        ),
      ),
    devicePermissionStatus: (request) =>
      attempt(async () =>
        bridge.devicePermissionStatus
          ? convert.toDevicePermissionStatus(
              await bridge.devicePermissionStatus(
                convert.fromHostDevicePermissionRequest(request),
              ),
            )
          : bindings.DevicePermissionStatus.NotApplicable,
      ),
    setExpandedCardCovered: async () =>
      bindings.ExpandedCardCoverOutcome.Unsupported,
    turnExpandedCard: async () => bindings.ExpandedCardTurnOutcome.Unsupported,
    remotePermission: (config, request) =>
      attempt(async () =>
        convert.toPermissionDecision(
          await bridge.remotePermission(product(config), {
            permission: convert.fromRemotePermission(request),
          }),
        ),
      ),
    authStateChanged: (state) =>
      notifyHost(() => bridge.authStateChanged(convert.fromAuthState(state))),
    coreStorageRead: (key) =>
      attempt(() => bridge.readCoreStorage(CoreStorageKey.dec(key))),
    coreStorageWrite: (key, value) =>
      attempt(() => bridge.writeCoreStorage(CoreStorageKey.dec(key), value)),
    coreStorageClear: (key) =>
      attempt(() => bridge.clearCoreStorage(CoreStorageKey.dec(key))),
    chainConnect: (genesis) =>
      attempt(async () => {
        const id = ++connectionId;
        const connection = await bridge.chainConnect(
          bytesToHex(genesis),
          (json) => {
            if (!disposed) events.notifyChainResponse(id, json);
          },
        );
        if (!connection) return undefined;
        if (disposed) {
          connection.close();
          throw rejection("Host shut down while connecting");
        }
        connections.set(id, connection);
        return id;
      }),
    chainSend: (id, request) => {
      const connection = connections.get(id);
      if (!connection) throw rejection("Connection is closed");
      try {
        connection.send(request);
      } catch (error) {
        throw rejection(error);
      }
    },
    chainClose: (id) => {
      const connection = connections.get(id);
      connections.delete(id);
      try {
        connection?.close();
      } catch (error) {
        throw rejection(error);
      }
    },
    confirmUserAction: (review) =>
      attempt(() =>
        bridge.confirmUserAction(convert.fromUserConfirmationReview(review)),
      ),
    confirmPermission: (review) =>
      attempt(async () =>
        convert.toPermissionDecision(
          await bridge.confirmPermission(
            convert.fromUserConfirmationReview(review),
          ),
        ),
      ),
    lookupPreimage: (key, options) =>
      first<Uint8Array | undefined>(
        (item, error) => bridge.lookupPreimage(key, item, error),
        options?.signal,
      ),
    subscribePreimage: (key, observer) =>
      own<Uint8Array | undefined>(
        (item, error) => bridge.lookupPreimage(key, item, error),
        (value) => observer.onUpdate(value),
        (error) => observer.onError(rejection(error)),
        () => observer.uniffiDestroy(),
      ),
    subscribeStorage: (key, observer) =>
      own<HostLocalStorageChangeItem>(
        (item, error) => bridge.subscribeStorage(key, item, error),
        (value) =>
          observer.onUpdate(
            value.value === undefined ? undefined : hexToBytes(value.value),
          ),
        (error) => observer.onError(rejection(error)),
        () => observer.uniffiDestroy(),
      ),
    currentTheme: () => theme(),
    currentLocale: () => locale(),
    featureSupported: (request) =>
      attempt(
        async () =>
          (
            await bridge.featureSupported(
              convert.fromHostFeatureSupportedRequest(request),
            )
          ).supported,
      ),
    transactionExtensionVersions: () =>
      attempt(async () =>
        convert.toExtensionVersionMap(
          await bridge.transactionExtensionVersions(),
        ),
      ),
    requestWorkerTransition: (id, transition) =>
      notifyHost(() =>
        hooks.requestWorkerTransition?.(
          id,
          transition === bindings.WorkerTransition.Start ? "Start" : "Stop",
        ),
      ),
    workerCrashing: (id, crashes) =>
      notifyHost(() => hooks.workerCrashing?.(id, crashes)),
    devicePaired: (device) => notifyHost(() => hooks.devicePaired?.(device)),
    durableWorkChanged: () => {},
    currentInstallation: async () => {
      throw rejection("Installation storage is unavailable on this host");
    },
    encryptedStorageRead: async () => {
      throw rejection("Encrypted storage is unavailable on this host");
    },
    encryptedStorageWrite: async () => {
      throw rejection("Encrypted storage is unavailable on this host");
    },
    encryptedStorageDelete: async () => {
      throw rejection("Encrypted storage is unavailable on this host");
    },
    localStorageRead: (key) => attempt(() => bridge.read(key), storageError),
    localStorageWrite: (key, value) =>
      attempt(() => bridge.write(key, value), storageError),
    localStorageClear: (key) => attempt(() => bridge.clear(key), storageError),
    clearProductStorage: (id) =>
      attempt(() => bridge.clearProduct(id), storageError),
  };
  const capabilities: Native.HostCapabilities = {
    chat:
      bridge.createChatRoom &&
      bridge.registerChatBot &&
      bridge.postChatMessage &&
      bridge.setChatRoomFooter &&
      bridge.subscribeChatRooms &&
      bridge.chatRoom
        ? {
            createRoom: (
              config,
              roomId,
              roomIdSource,
              name,
              icon,
              roomConfig,
            ) =>
              attempt(
                async () =>
                  convert.toChatRoomRegistrationStatus(
                    await bridge.createChatRoom!(product(config), roomId, {
                      roomIdSource,
                      name,
                      icon:
                        icon === undefined
                          ? undefined
                          : convert.fromImageSource(icon),
                      config: convert.fromChatRoomConfig(roomConfig),
                    }),
                  ),
                (error) =>
                  tagged(error, "PermissionDenied")
                    ? new bindings.HostChatCreateRoomError.PermissionDenied()
                    : new bindings.HostChatCreateRoomError.Unknown({
                        reason: reason(error),
                      }),
              ),
            registerBot: (config, botId, name, icon) =>
              attempt(async () =>
                convert.toChatBotRegistrationStatus(
                  (
                    await bridge.registerChatBot!(product(config), {
                      botId,
                      name,
                      icon,
                    })
                  ).status,
                ),
              ),
            postMessage: (config, roomId, content, alt) =>
              attempt(
                async () =>
                  (
                    await bridge.postChatMessage!(product(config), {
                      roomId,
                      payload: convert.fromChatMessageContent(content),
                      alt,
                    })
                  ).messageId,
              ),
            setRoomFooter: (config, roomId, footer) =>
              attempt(() =>
                bridge.setChatRoomFooter!(product(config), {
                  roomId,
                  footer: convert.fromChatRoomFooter(footer),
                }),
              ),
            listRooms: (config, options) =>
              attempt(async () =>
                (
                  await first<HostChatListSubscribeItem>(
                    (item, error) =>
                      bridge.subscribeChatRooms!(product(config), item, error),
                    options?.signal,
                  )
                ).rooms.map(convert.toChatRoom),
              ),
            subscribeRooms: (config, observer) =>
              own<HostChatListSubscribeItem>(
                (item, error) =>
                  bridge.subscribeChatRooms!(product(config), item, error),
                (value) =>
                  observer.onUpdate(convert.toHostChatListSubscribeItem(value)),
                (error) => observer.onError(rejection(error)),
                () => observer.uniffiDestroy(),
              ),
            room: (config, roomId) =>
              attempt(async () =>
                convert.toChatRoomState(
                  await bridge.chatRoom!(product(config), roomId),
                ),
              ),
            setRoomMetadata: (config, roomId, metadata) =>
              attempt(async () =>
                convert.toChatRoomChangeOutcome(
                  (await bridge.setChatRoomMetadata?.(product(config), {
                    roomId,
                    metadata: convert.fromChatRoomMetadata(metadata),
                  })) ?? "Unsupported",
                ),
              ),
            setRoomPreview: (config, roomId, preview) =>
              attempt(async () =>
                convert.toChatRoomChangeOutcome(
                  (await bridge.setChatRoomPreview?.(product(config), {
                    roomId,
                    preview: convert.fromChatRoomPreview(preview),
                  })) ?? "Unsupported",
                ),
              ),
            deleteRoom: (config, roomId) =>
              attempt(async () =>
                convert.toChatRoomChangeOutcome(
                  (await bridge.deleteChatRoom?.(product(config), {
                    roomId,
                  })) ?? "Unsupported",
                ),
              ),
            updateFeed: (config, roomId, update, persist) =>
              attempt(async () =>
                convert.toChatRoomChangeOutcome(
                  (await bridge.updateChatFeed?.(
                    product(config),
                    { roomId, update: convert.fromChatFeedUpdate(update) },
                    persist,
                  )) ?? "Unsupported",
                ),
              ),
          }
        : undefined,
    contacts:
      bridge.pickContact && bridge.contactUsernames
        ? {
            pickContact: (config) =>
              attempt(async () =>
                convert.toHostContactPick(
                  await bridge.pickContact!(product(config)),
                ),
              ),
            contactUsernames: (config) =>
              attempt(async () =>
                convert.toHostContactUsernames(
                  await bridge.contactUsernames!(product(config)),
                ),
              ),
          }
        : undefined,
    game:
      bridge.scheduleGameReminder && bridge.cancelGameReminder
        ? {
            scheduleReminder: (config, startsAt) =>
              attempt(async () =>
                convert.toHostRemindNextGameResponse(
                  await bridge.scheduleGameReminder!(product(config), startsAt),
                ),
              ),
            cancelReminder: (config) =>
              attempt(() => bridge.cancelGameReminder!(product(config))),
          }
        : undefined,
    scanner: bridge.scanCode
      ? {
          scanCode: (config, request) =>
            attempt(async () =>
              convert.toHostScan(
                await bridge.scanCode!(
                  product(config),
                  convert.fromHostScannerScanRequest(request),
                ),
              ),
            ),
        }
      : undefined,
    stack: hooks.stack,
    stackFetch: hooks.stackFetch ?? Boolean(hooks.stack),
    pocket:
      bridge.subscribePocketCards && bridge.removePocketCard
        ? {
            subscribePocketCards: (config, observer) =>
              own<HostPocketListSubscribeItem>(
                (item, error) =>
                  bridge.subscribePocketCards!(product(config), item, error),
                (value) =>
                  observer.onUpdate(
                    convert.toHostPocketListSubscribeItem(value),
                  ),
                (error) => observer.onError(rejection(error)),
                () => observer.uniffiDestroy(),
              ),
            removePocketCard: (config, request) =>
              attempt(
                () =>
                  bridge.removePocketCard!(
                    product(config),
                    convert.fromHostPocketRemoveCardRequest(request),
                  ),
                (error) =>
                  tagged(error, "Privileged")
                    ? new bindings.HostPocketRemoveCardError.Privileged()
                    : new bindings.HostPocketRemoveCardError.Unknown({
                        reason: reason(error),
                      }),
              ),
          }
        : undefined,
  };
  return { callbacks, capabilities, events, dispose };
}
