import { asProductId } from "@parity/truapi";
import { describe, expect, it } from "bun:test";
import { err, ok } from "neverthrow";
import { _void, hexToBytes, Result, str, Vector } from "@parity/truapi/scale";

import {
  ChatRoomRegistrationStatus,
  ExecutableKind,
  HostChatCreateRoomRequest,
  HostDevicePermissionRequest,
  HostFeatureSupportedRequest,
  HostFeatureSupportedResponse,
  HostPushNotificationRequest,
  HostPushNotificationResponse,
  HostThemeSubscribeItem,
  HostValidatorCloseRequest,
  HostValidatorError,
  HostValidatorOpenRequest,
  HostValidatorOpenResponse,
  ValidatorAuthority,
  RemotePermissionRequest,
  ReceivingWatch,
  ReceivingReceiptKind,
  HostNotificationReceiptResult,
} from "@parity/truapi";
import type {
  GenericError,
  HostSignPayloadData,
  HostThemeSubscribeItem as HostThemeSubscribeItemValue,
  ThemeVariant,
} from "@parity/truapi";

import { createWasmRawCallbacks } from "./generated/host-callbacks-adapter.js";
import {
  AuthState,
  ContactSelection,
  CoreStorageKey,
  HostContactsPick,
  NativeChatFilePickRequest,
  NativeChatFileExportRequest,
  NativeChatPickedFile,
  NativeCoinageRequest,
  NativeCoinageResponse,
  ReceivingAuthority,
  PermissionDecision,
  PlacedAvatars,
  PresentedContactProfile,
  ProductContext,
  UserConfirmationReview,
} from "./generated/host-callbacks.js";
import { makeHostCallbacks, settle } from "./test-support.js";
import { createNotificationReceiverCallbacks } from "./runtime.js";

// The generated `createWasmRawCallbacks` adapter speaks the symmetric SCALE
// byte boundary: codec-typed requests arrive as `Uint8Array` and are decoded
// for the typed host callback; codec-typed responses are SCALE-encoded back to
// `Uint8Array`. Primitives, strings and byte blobs pass through unchanged.

const GENESIS = `0x${"11".repeat(32)}` as `0x${string}`;

it("keeps receiving state at its native SCALE slot rather than another host capability's slot", () => {
  expect(CoreStorageKey.enc({ tag: "NotificationReceiving" })).toEqual(new Uint8Array([20]));
  expect(CoreStorageKey.dec(new Uint8Array([20])).tag).toBe("NotificationReceiving");
});

const uploadReview = {
  tag: "PreimageSubmit",
  value: {
    size: 42n,
    productId: asProductId("playground.dot"),
    rootPublicKey: `0x${"11".repeat(32)}`,
    genesisHash: `0x${"22".repeat(32)}`,
    automaticMaxBytes: 1024n,
    automaticMaxUploads: 3,
    automaticWindowSeconds: 60,
  },
} as const satisfies UserConfirmationReview;

it.each([
  {
    tag: "IdentityDisclosure",
    value: { productId: asProductId("playground.dot") },
  },
  uploadReview,
] satisfies UserConfirmationReview[])(
  "preserves the review scope and explicit consent for $tag",
  async (review) => {
    for (const decision of ["AllowOnce", "AllowAlways", "Deny"] as const) {
      const reviews: UserConfirmationReview[] = [];
      const raw = createWasmRawCallbacks(
        makeHostCallbacks({
          userConfirmation: {
            confirmPermission: async (request) => {
              reviews.push(request);
              return decision;
            },
          },
        }),
      );
      const encoded = await raw.confirmPermission(
        UserConfirmationReview.enc(review),
      );
      expect({ decision: PermissionDecision.dec(encoded), reviews }).toEqual({
        decision,
        reviews: [review],
      });
    }
  },
);

const receivingAuthority: ReceivingAuthority = {
  productId: "playground.dot", account: "11".repeat(32), environment: "paseo",
  artifact: "22".repeat(32), genesis: "33".repeat(32), generation: 7n,
  osPermission: true, transportReady: false,
};

it("keeps receiving authority host-owned and preserves forever mute across SCALE", async () => {
  const authority = receivingAuthority;
  const watches: ReceivingWatch[] = [{
    id: "group", genesis: authority.genesis, channel: "44".repeat(32),
    topics: ["55".repeat(32)], senders: ["66".repeat(32)],
    expiresAt: 1_800_000_000_000n, mutedUntil: (1n << 64n) - 1n, route: "/group",
  }];
  const calls: unknown[] = [];
  const raw = createWasmRawCallbacks(makeHostCallbacks({
    notifications: {
      receiverAuthority: async (productId) => {
        calls.push(productId);
        return authority;
      },
      receiverConsent: async (scope, policies) => {
        calls.push({ scope, policies });
        return false;
      },
      receiverCommand: async (productId, action, payload) => {
        calls.push({ productId, action, payload });
        throw new Error("owner unavailable");
      },
    },
  }));
  const encoded = await raw.receiverAuthority!("playground.dot");
  expect(ReceivingAuthority.dec(encoded!)).toEqual(authority);
  expect(await raw.receiverConsent!(ReceivingAuthority.enc(authority), Vector(ReceivingWatch).enc(watches))).toBe(false);
  const payload = new Uint8Array([1, 2]);
  await expect(raw.receiverCommand!("playground.dot", 4, payload)).rejects.toThrow("owner unavailable");
  expect(calls).toEqual([
    "playground.dot", { scope: authority, policies: watches },
    { productId: "playground.dot", action: 4, payload },
  ]);
});

it("does not claim receiving support when callbacks are absent", async () => {
  const raw = createWasmRawCallbacks(makeHostCallbacks());
  expect(await raw.receiverAuthority!("playground.dot")).toBeUndefined();
  expect(await raw.receiverCommand!("playground.dot", 2, new Uint8Array())).toBeUndefined();
  const authority = ReceivingAuthority.enc(receivingAuthority);
  const watches = Vector(ReceivingWatch).enc([]);
  await expect(raw.receiverConsent!(authority, watches)).rejects.toThrow("background receiving unsupported");
  await expect(raw.receiverChanged!()).rejects.toThrow("background receiving unsupported");
  await expect(raw.activationEvents!()).rejects.toThrow("notification activation is unsupported");
  const standalone = createNotificationReceiverCallbacks({
    readReceivingState: () => undefined,
    writeReceivingState: () => { throw new Error("storage unavailable"); },
  });
  expect(await standalone.receiverAuthority("playground.dot")).toBeUndefined();
  await expect(standalone.receiverConsent(authority, watches)).rejects.toThrow("background receiving unsupported");
  await expect(standalone.receiverChanged()).rejects.toThrow("background receiving unsupported");
  await expect(standalone.writeReceivingState(new Uint8Array())).rejects.toThrow("storage unavailable");
});

it("preserves confirmed versus pending display in the receipt wire payload", () => {
  expect(ReceivingReceiptKind.enc("Foreground")).toEqual(new Uint8Array([0]));
  expect(ReceivingReceiptKind.enc("Read")).toEqual(new Uint8Array([1]));
  expect(ReceivingReceiptKind.enc("Displayed")).toEqual(new Uint8Array([2]));
  expect(HostNotificationReceiptResult.enc({ displayed: false, displayPending: true }))
    .toEqual(new Uint8Array([0, 1]));
  expect(HostNotificationReceiptResult.dec(new Uint8Array([1, 0])))
    .toEqual({ displayed: true, displayPending: false });
});

it("preserves the deployed Validator permission discriminant", () => {
  const request = {
    permission: {
      tag: "Validator" as const,
      value: { genesis: GENESIS, account: GENESIS, execution: "7" },
    },
  };
  const bytes = RemotePermissionRequest.enc(request);
  expect(bytes).toEqual(Uint8Array.from([112, ...Array(64).fill(0x11), 4, 0x37]));
  expect(RemotePermissionRequest.dec(bytes)).toEqual(request);
});

it("preserves custody refusals including close across the callback boundary", async () => {
  const refuse = async () => ({
    success: false as const,
    value: { tag: "Poisoned" as const },
  });
  const raw = createWasmRawCallbacks({
    ...makeHostCallbacks(),
    validator: {
      validatorOpen: refuse,
      validatorCommit: refuse,
      validatorSign: refuse,
      validatorVrfOutput: refuse,
      validatorTicketProve: refuse,
      validatorEntropySource: refuse,
      validatorSeal: refuse,
      validatorFullSign: refuse,
      validatorAuditProve: refuse,
      validatorClose: refuse,
      validatorRevoke: () => {},
    },
  });
  const authority = ValidatorAuthority.enc({
    productId: "validator.paseo",
    account: GENESIS,
    executionId: "7",
  });
  const opened = await raw.validatorOpen!(
    authority,
    HostValidatorOpenRequest.enc({
      tag: "Acquire",
      value: { genesis: GENESIS },
    }),
  );
  expect(
    Result(HostValidatorOpenResponse, HostValidatorError).dec(opened),
  ).toEqual(await refuse());
  const closed = await raw.validatorClose!(
    authority,
    HostValidatorCloseRequest.enc({ handle: "owner" }),
  );
  expect(Result(_void, HostValidatorError).dec(closed)).toEqual(await refuse());
});

const defaultTheme = (variant: ThemeVariant): HostThemeSubscribeItemValue => ({
  name: { tag: "Default" },
  variant,
});

const namedTheme = (
  name: string,
  variant: ThemeVariant,
): HostThemeSubscribeItemValue => ({
  name: { tag: "Custom", value: name },
  variant,
});
const PRODUCT_ACCOUNT = {
  dotNsIdentifier: asProductId("playground.dot"),
  derivationIndex: { tag: "Index" as const, value: 0 },
};
const PROOF_CONTEXT = {
  productId: asProductId("playground.dot"),
  suffix: { tag: "Index" as const, value: 0 },
};
const RING_LOCATION = {
  chainId: GENESIS,
  junctions: [{ tag: "PalletInstance" as const, value: 67 }],
};
const SIGN_PAYLOAD: HostSignPayloadData = {
  blockHash: GENESIS,
  blockNumber: "0x01",
  era: "0x00",
  genesisHash: GENESIS,
  method: "0x0102",
  nonce: "0x00",
  specVersion: "0x01",
  tip: "0x00",
  transactionVersion: "0x01",
  signedExtensions: [],
  version: 4,
  assetId: undefined,
  metadataHash: undefined,
  mode: undefined,
};

describe("createWasmRawCallbacks", () => {
  it("leaves the native callback absent for the built-in Rust wallet", () => {
    const raw = createWasmRawCallbacks(makeHostCallbacks());
    expect(raw.nativeCoinage).toBeUndefined();
  });

  it("rejects malformed native registration rather than enabling the Rust wallet", () => {
    for (const coinageWallet of [null, false, {}, { nativeCoinage: 1 }]) {
      expect(() =>
        createWasmRawCallbacks({
          ...makeHostCallbacks(),
          coinageWallet: coinageWallet as never,
        }),
      ).toThrow();
    }
  });

  it("keeps the registered native wallet after rejection or infrastructure failure", async () => {
    const host = makeHostCallbacks({
      coinageWallet: {
        nativeCoinage: async (request) => {
          if (request.operation.tag === "Reconcile")
            throw new Error("private native memo bearer material");
          return { tag: "Failed", value: { reason: "Unavailable" } };
        },
      },
    });
    const native = createWasmRawCallbacks(host);
    const request = NativeCoinageRequest.enc({
      scope: {
        rootPublicKey: new Uint8Array(32),
        genesisHash: new Uint8Array(32),
      },
      operation: { tag: "Denomination" },
    });
    expect(
      NativeCoinageResponse.dec(await native.nativeCoinage!(request)),
    ).toEqual({
      tag: "Failed",
      value: { reason: "Unavailable" },
    });
    const infrastructureFailure = native.nativeCoinage!(
      NativeCoinageRequest.enc({
        scope: {
          rootPublicKey: new Uint8Array(32),
          genesisHash: new Uint8Array(32),
        },
        operation: { tag: "Reconcile" },
      }),
    );
    await expect(infrastructureFailure).rejects.toThrow();
    await infrastructureFailure.catch((error: Error) => {
      expect(error.message).not.toContain("bearer material");
    });
    // Neither mutation of the source group nor failure changes the captured service.
    host.coinageWallet!.nativeCoinage = async () => ({ tag: "Done" });
    host.coinageWallet = undefined;
    expect(
      NativeCoinageResponse.dec(await native.nativeCoinage!(request)),
    ).toEqual({
      tag: "Failed",
      value: { reason: "Unavailable" },
    });
  });

  it("fails every file operation closed when the embedding has no custody backend", async () => {
    const raw = createWasmRawCallbacks(makeHostCallbacks());
    const context = {
      productId: "chat.dot",
      peerIdentity: new Uint8Array(32),
      peerUsername: undefined,
    };
    const pick = NativeChatFilePickRequest.enc({ ...context, maxFiles: 1 });
    const save = NativeChatFileExportRequest.enc({
      ...context,
      metadata: {
        mimeType: "application/octet-stream",
        sizeBytes: 0,
        kind: { tag: "File" },
      },
    });
    for (const operation of [
      () => raw.pickChatFiles(pick),
      () => raw.readChatFile("source", 0n, 0),
      () => raw.releaseChatFile("source"),
      () => raw.beginChatFileExport(save),
      () => raw.writeChatFileExport("export", 0n, new Uint8Array()),
      () => raw.finishChatFileExport("export"),
      () => raw.cancelChatFileExport("export"),
    ]) {
      await expect(operation()).rejects.toThrow();
    }
  });

  it("distinguishes explicit file cancellation from unavailable custody", async () => {
    const raw = createWasmRawCallbacks(
      makeHostCallbacks({
        nativeChatFiles: {
          pickChatFiles: async () => [],
          beginChatFileExport: async () => undefined,
        },
      }),
    );
    const context = {
      productId: "chat.dot",
      peerIdentity: new Uint8Array(32),
      peerUsername: undefined,
    };
    expect(
      Vector(NativeChatPickedFile).dec(
        await raw.pickChatFiles(
          NativeChatFilePickRequest.enc({ ...context, maxFiles: 1 }),
        ),
      ),
    ).toEqual([]);
    const cancelled = await raw.beginChatFileExport(
      NativeChatFileExportRequest.enc({
        ...context,
        metadata: {
          mimeType: "application/octet-stream",
          sizeBytes: 0,
          kind: { tag: "File" },
        },
      }),
    );
    expect(cancelled == null).toBe(true);
  });

  it("does not invent an identity search provider for hosts that omit it", () => {
    const raw = createWasmRawCallbacks(makeHostCallbacks());
    expect(raw.identityUsernameCandidates).toBeUndefined();
  });

  it("encodes username candidate accounts as one SCALE vector", async () => {
    const first = new Uint8Array(32).fill(0x11);
    const second = new Uint8Array(32).fill(0x22);
    const raw = createWasmRawCallbacks(
      makeHostCallbacks({
        identityBackend: {
          identityUsernameCandidates: async () => [first, second],
        },
      }),
    );

    expect(
      await raw.identityUsernameCandidates!("alice", new Uint8Array(32)),
    ).toEqual(new Uint8Array([8, ...first, ...second]));
  });

  it("keeps backend failure distinct from a successful empty search", async () => {
    const raw = createWasmRawCallbacks(
      makeHostCallbacks({
        identityBackend: {
          identityUsernameCandidates: async (username) => {
            if (username === "unavailable")
              throw new Error("authentication expired");
            return [];
          },
        },
      }),
    );

    await expect(
      raw.identityUsernameCandidates!("unavailable", new Uint8Array(32)),
    ).rejects.toThrow("authentication expired");
    expect(
      await raw.identityUsernameCandidates!("absent", new Uint8Array(32)),
    ).toEqual(new Uint8Array([0]));
  });

  it("decodes requests and encodes typed responses", async () => {
    const writes: [string, number[]][] = [];
    const clears: string[] = [];
    const cancelled: number[] = [];
    const askedBy: ProductContext[] = [];
    const worker: ProductContext = {
      productId: asProductId("camera.dot"),
      executionKind: "Worker",
    };
    const raw = createWasmRawCallbacks(
      makeHostCallbacks({
        notifications: {
          pushNotification: async (notification) => ({
            id: notification.text.length,
          }),
          cancelNotification: async (id) => {
            cancelled.push(id);
          },
        },
        permissions: {
          devicePermission: async (product, request) => {
            askedBy.push(product);
            return request === "Camera" ? "AllowAlways" : "Deny";
          },
          remotePermission: async (product, request) => {
            askedBy.push(product);
            return request.permission.tag === "ChainSubmit"
              ? "AllowOnce"
              : "Deny";
          },
        },
        features: {
          featureSupported: async (request) => ({
            supported:
              request.tag === "Chain" && request.value.genesisHash === GENESIS,
          }),
        },
        productStorage: {
          read: async (key) => new TextEncoder().encode(`read:${key}`),
          write: async (key, value) => {
            writes.push([key, [...value]]);
          },
          clear: async (key) => {
            clears.push(key);
          },
        },
      }),
    );

    expect(
      HostPushNotificationResponse.dec(
        await raw.pushNotification!(
          HostPushNotificationRequest.enc({
            text: "hello",
            deeplink: undefined,
            scheduledAt: undefined,
          }),
        ),
      ).id,
    ).toBe(5);
    expect(
      PermissionDecision.dec(
        await raw.devicePermission!(
          ProductContext.enc(worker),
          HostDevicePermissionRequest.enc("Camera"),
        ),
      ),
    ).toBe("AllowAlways");
    expect(
      PermissionDecision.dec(
        await raw.remotePermission!(
          ProductContext.enc(worker),
          RemotePermissionRequest.enc({
            permission: { tag: "ChainSubmit" },
          }),
        ),
      ),
    ).toBe("AllowOnce");
    expect(askedBy).toEqual([worker, worker]);
    expect(
      HostFeatureSupportedResponse.dec(
        await raw.featureSupported!(
          HostFeatureSupportedRequest.enc({
            tag: "Chain",
            value: { genesisHash: GENESIS },
          }),
        ),
      ).supported,
    ).toBe(true);
    expect(await raw.read!("session")).toEqual(
      new TextEncoder().encode("read:session"),
    );

    await raw.write!("session", new Uint8Array([1, 2, 3]));
    await raw.clear!("session");
    await raw.cancelNotification?.(9);

    expect(writes).toEqual([["session", [1, 2, 3]]]);
    expect(clears).toEqual(["session"]);
    expect(cancelled).toEqual([9]);
  });

  it("bridges lifecycle, confirmations, and preimage callbacks", async () => {
    const calls: unknown[][] = [];
    async function* preimages() {
      yield ok(undefined);
      yield ok(new Uint8Array([4, 5, 6]));
    }

    const raw = createWasmRawCallbacks(
      makeHostCallbacks({
        auth: {
          authStateChanged: (state) => {
            calls.push(["authStateChanged", state]);
          },
        },
        coreStorage: {
          readCoreStorage: async (key) =>
            key.tag === "AuthSession" ? new Uint8Array([1, 2, 3]) : undefined,
          writeCoreStorage: async (key, value) => {
            calls.push(["writeCoreStorage", key, [...value]]);
          },
          clearCoreStorage: async (key) => {
            calls.push(["clearCoreStorage", key]);
          },
        },
        userConfirmation: {
          confirmUserAction: async (review) => {
            switch (review.tag) {
              case "SignPayload":
                return (
                  review.value.tag === "Product" &&
                  review.value.value.callingProductId === "playground.dot" &&
                  review.value.value.request.account.dotNsIdentifier ===
                    "playground.dot" &&
                  review.value.value.request.payload.method === "0x0102"
                );
              case "SignRaw":
                return (
                  review.value.tag === "Product" &&
                  review.value.value.callingProductId === "playground.dot" &&
                  review.value.value.watermarked === false &&
                  review.value.value.request.payload.tag === "Bytes" &&
                  review.value.value.request.payload.value.bytes === "0x0304"
                );
              case "CreateTransaction":
                return (
                  review.value.tag === "Product" &&
                  review.value.value.callingProductId === "playground.dot" &&
                  review.value.value.payload.signer.derivationIndex.tag ===
                    "Index" &&
                  review.value.value.payload.callData === "0x0506"
                );
              case "AccountAlias":
                return (
                  review.value.callingProductId === "playground.dot" &&
                  review.value.context.productId === "playground.dot" &&
                  review.value.ringLocation.junctions[0]?.tag ===
                    "PalletInstance"
                );
              case "CreateProof":
                return (
                  review.value.callingProductId === "playground.dot" &&
                  review.value.context.suffix.tag === "Index" &&
                  review.value.message[0] === 7
                );
              case "AccountAccess":
                return (
                  review.value.requestingProductId === "playground.dot" &&
                  review.value.targetProductId === "wallet.dot"
                );
              case "ResourceAllocation":
                return (
                  review.value.resources[0]?.tag === "StatementStoreAllowance"
                );
              case "PreimageSubmit":
                calls.push([
                  "confirmUserAction:PreimageSubmit",
                  review.value.size,
                ]);
                return review.value.size === 42n;
              default:
                return false;
            }
          },
        },
        preimage: {
          lookupPreimage: (key) => {
            calls.push(["lookupPreimage", [...key]]);
            return preimages();
          },
        },
      }),
    );

    const preimageEvents: (number[] | null)[] = [];
    const preimageErrors: string[] = [];
    const disposePreimages = raw.lookupPreimage!(
      new Uint8Array([9]),
      (value) => preimageEvents.push(value ? [...value] : null),
      (error) => preimageErrors.push(error.reason),
    );

    raw.authStateChanged?.(
      AuthState.enc({
        tag: "Pairing",
        value: { deeplink: "polkadotapp://example" },
      }),
    );
    const authSessionKey = CoreStorageKey.enc({ tag: "AuthSession" });
    expect(await raw.readCoreStorage!(authSessionKey)).toEqual(
      new Uint8Array([1, 2, 3]),
    );
    await raw.writeCoreStorage!(authSessionKey, new Uint8Array([3, 2, 1]));
    await raw.clearCoreStorage!(authSessionKey);
    expect(
      await raw.confirmUserAction?.(
        UserConfirmationReview.enc({
          tag: "SignPayload",
          value: {
            tag: "Product",
            value: {
              callingProductId: asProductId("playground.dot"),
              request: {
                account: PRODUCT_ACCOUNT,
                payload: SIGN_PAYLOAD,
              },
            },
          },
        }),
      ),
    ).toBe(true);
    expect(
      await raw.confirmUserAction?.(
        UserConfirmationReview.enc({
          tag: "SignRaw",
          value: {
            tag: "Product",
            value: {
              callingProductId: asProductId("playground.dot"),
              request: {
                account: PRODUCT_ACCOUNT,
                payload: {
                  tag: "Bytes",
                  value: { bytes: "0x0304" },
                },
              },
              watermarked: false,
            },
          },
        }),
      ),
    ).toBe(true);
    expect(
      await raw.confirmUserAction?.(
        UserConfirmationReview.enc({
          tag: "CreateTransaction",
          value: {
            tag: "Product",
            value: {
              callingProductId: asProductId("playground.dot"),
              payload: {
                signer: PRODUCT_ACCOUNT,
                genesisHash: GENESIS,
                callData: "0x0506",
                extensions: [],
                txExtVersion: 0,
                contacts: [],
              },
            },
          },
        }),
      ),
    ).toBe(true);
    expect(
      await raw.confirmUserAction?.(
        UserConfirmationReview.enc({
          tag: "AccountAlias",
          value: {
            callingProductId: asProductId("playground.dot"),
            context: PROOF_CONTEXT,
            ringLocation: RING_LOCATION,
          },
        }),
      ),
    ).toBe(true);
    expect(
      await raw.confirmUserAction?.(
        UserConfirmationReview.enc({
          tag: "CreateProof",
          value: {
            callingProductId: asProductId("playground.dot"),
            context: PROOF_CONTEXT,
            ringLocation: RING_LOCATION,
            message: new Uint8Array([7, 8]),
          },
        }),
      ),
    ).toBe(true);
    expect(
      await raw.confirmUserAction?.(
        UserConfirmationReview.enc({
          tag: "AccountAccess",
          value: {
            requestingProductId: asProductId("playground.dot"),
            targetProductId: asProductId("wallet.dot"),
          },
        }),
      ),
    ).toBe(true);
    expect(
      await raw.confirmUserAction?.(
        UserConfirmationReview.enc({
          tag: "ResourceAllocation",
          value: {
            callingProductId: asProductId("playground.dot"),
            resources: [{ tag: "StatementStoreAllowance" }],
          },
        }),
      ),
    ).toBe(true);
    expect(
      await raw.confirmUserAction?.(
        UserConfirmationReview.enc(uploadReview),
      ),
    ).toBe(true);

    await settle();

    expect(preimageEvents).toEqual([null, [4, 5, 6]]);
    expect(calls).toEqual([
      ["lookupPreimage", [9]],
      [
        "authStateChanged",
        { tag: "Pairing", value: { deeplink: "polkadotapp://example" } },
      ],
      ["writeCoreStorage", { tag: "AuthSession", value: undefined }, [3, 2, 1]],
      ["clearCoreStorage", { tag: "AuthSession", value: undefined }],
      ["confirmUserAction:PreimageSubmit", 42n],
    ]);

    disposePreimages?.();
  });

  it("omits the chat callbacks when the host does not serve chat", () => {
    const raw = createWasmRawCallbacks(makeHostCallbacks());

    expect(raw.createChatRoom).toBeUndefined();
    expect(raw.registerChatBot).toBeUndefined();
    expect(raw.postChatMessage).toBeUndefined();
    expect(raw.subscribeChatRooms).toBeUndefined();
  });

  it("adapts the chat callbacks when the host serves chat", async () => {
    const seen: string[] = [];
    const raw = createWasmRawCallbacks(
      makeHostCallbacks({
        chat: {
          createChatRoom: async (product, roomId, request) => {
            seen.push(`${product.productId}:${roomId}:${request.roomIdSource}`);
            return "Exists";
          },
        },
      }),
    );

    const product = ProductContext.enc({
      productId: asProductId("chat.dot"),
      executionKind: "Worker",
    });
    const request = HostChatCreateRoomRequest.enc({
      roomIdSource: "support",
      name: "Support",
      icon: "",
      config: {
        productSource: false,
        reactionDetails: false,
        reportSeen: false,
      },
    });
    const response = await raw.createChatRoom!(product, "0x01", request);

    expect(seen).toEqual(["chat.dot:0x01:support"]);
    expect(ChatRoomRegistrationStatus.dec(response)).toEqual("Exists");
  });

  it("adapts typed result subscriptions", async () => {
    async function* themes() {
      yield ok<HostThemeSubscribeItemValue>(namedTheme("midnight", "Dark"));
      yield ok<HostThemeSubscribeItemValue>(defaultTheme("Light"));
    }

    const raw = createWasmRawCallbacks(
      makeHostCallbacks({
        theme: {
          subscribeTheme: () => themes(),
        },
      }),
    );
    const seen: HostThemeSubscribeItemValue[] = [];
    const themeErrors: string[] = [];
    const dispose = raw.subscribeTheme?.(
      (theme) => seen.push(HostThemeSubscribeItem.dec(theme!)),
      (error) => themeErrors.push(error.reason),
    );

    await settle();

    expect(seen).toEqual([
      namedTheme("midnight", "Dark"),
      defaultTheme("Light"),
    ]);
    dispose?.();
  });

  it("propagates typed result subscription errors", async () => {
    async function* themes() {
      yield ok<HostThemeSubscribeItemValue>(defaultTheme("Dark"));
      yield err<HostThemeSubscribeItemValue, GenericError>({
        reason: "theme stream failed",
      });
    }

    const raw = createWasmRawCallbacks(
      makeHostCallbacks({
        theme: {
          subscribeTheme: () => themes(),
        },
      }),
    );
    const seen: HostThemeSubscribeItemValue[] = [];
    const errors: GenericError[] = [];
    const dispose = raw.subscribeTheme?.(
      (theme) => seen.push(HostThemeSubscribeItem.dec(theme!)),
      (error) => errors.push(error),
    );

    await settle();

    expect(seen).toEqual([defaultTheme("Dark")]);
    expect(errors).toEqual([{ reason: "theme stream failed" }]);
    dispose?.();
  });

  it("propagates thrown subscription iterator errors", async () => {
    async function* themes() {
      yield ok<HostThemeSubscribeItemValue>(defaultTheme("Dark"));
      throw new Error("theme iterator failed");
    }

    const raw = createWasmRawCallbacks(
      makeHostCallbacks({
        theme: {
          subscribeTheme: () => themes(),
        },
      }),
    );
    const seen: HostThemeSubscribeItemValue[] = [];
    const errors: GenericError[] = [];
    const dispose = raw.subscribeTheme?.(
      (theme) => seen.push(HostThemeSubscribeItem.dec(theme!)),
      (error) => errors.push(error),
    );

    await settle();

    expect(seen).toEqual([defaultTheme("Dark")]);
    expect(errors).toEqual([{ reason: "theme iterator failed" }]);
    dispose?.();
  });

  it("bridges typed chain connections", async () => {
    const sent: string[] = [];
    const responses = ['{"jsonrpc":"2.0","id":1,"result":"ok"}'];
    let closes = 0;
    const raw = createWasmRawCallbacks(
      makeHostCallbacks({
        chain: {
          connect: async (genesisHash) => {
            expect([...genesisHash]).toEqual(Array(32).fill(0x11));
            return {
              send(request) {
                sent.push(request);
              },
              async *responses() {
                yield* responses;
              },
              close() {
                closes += 1;
              },
            };
          },
        },
      }),
    );

    expect(typeof raw.chainConnect).toBe("function");
    const received: string[] = [];
    const connection = await raw.chainConnect!(GENESIS, (json) =>
      received.push(json),
    );
    expect(connection).toBeTruthy();

    connection!.send('{"jsonrpc":"2.0","id":1,"method":"system_health"}');
    await settle();

    expect(sent).toEqual(['{"jsonrpc":"2.0","id":1,"method":"system_health"}']);
    expect(received).toEqual(responses);
    connection!.close();
    expect(closes).toBe(1);
  });

  it("keeps an unconfigured HOP provider unavailable", async () => {
    const raw = createWasmRawCallbacks(makeHostCallbacks());
    expect(
      Vector(str).dec(await raw.allowedHopEndpoints(hexToBytes(GENESIS))),
    ).toEqual([]);
    await expect(
      raw.hopConnect(GENESIS, "wss://hop.example", () => {}),
    ).rejects.toThrow();
  });

  it("requires an exact current trusted WSS endpoint before dialing HOP", async () => {
    const endpoint = "wss://hop.example/rpc";
    let allowed = [
      endpoint,
      "ws://hop.example/rpc",
      "wss://user@hop.example/rpc",
      "wss://hop.example/rpc#fragment",
    ];
    const dials: string[] = [];
    const sent: string[] = [];
    const received: string[] = [];
    let closes = 0;
    let closed = 0;
    const raw = createWasmRawCallbacks(
      makeHostCallbacks({
        hop: {
          async allowedHopEndpoints(genesis) {
            expect(genesis).toEqual(hexToBytes(GENESIS));
            return allowed;
          },
          async connectHop(genesis, url) {
            expect(genesis).toEqual(hexToBytes(GENESIS));
            dials.push(url);
            return {
              send: (request) => sent.push(request),
              async *responses() {
                yield '{"id":1,"result":"ok"}';
              },
              close() {
                closes += 1;
              },
            };
          },
        },
      }),
    );
    expect(
      Vector(str).dec(await raw.allowedHopEndpoints(hexToBytes(GENESIS))),
    ).toEqual(allowed);
    for (const denied of [
      "wss://HOP.example/rpc",
      "wss://other.example/rpc",
      ...allowed.slice(1),
    ]) {
      await expect(raw.hopConnect(GENESIS, denied, () => {})).rejects.toThrow();
    }
    const connection = await raw.hopConnect(
      GENESIS,
      endpoint,
      (response) => received.push(response),
      () => {
        closed += 1;
      },
    );
    connection!.send('{"id":1,"method":"hop_info"}');
    await settle();
    expect(dials).toEqual([endpoint]);
    expect(sent).toEqual(['{"id":1,"method":"hop_info"}']);
    expect(received).toEqual(['{"id":1,"result":"ok"}']);
    expect(closes).toBe(1);
    expect(closed).toBe(1);
    connection!.close();
    expect(closes).toBe(1);
    expect(() => connection!.send("{}")).toThrow();
    allowed = [];
    await expect(raw.hopConnect(GENESIS, endpoint, () => {})).rejects.toThrow();
    expect(dials).toEqual([endpoint]);
  });

  it("drops responses arriving after a connection is closed", async () => {
    const next = Promise.withResolvers<IteratorResult<string>>();
    let closes = 0;
    let returns = 0;
    const raw = createWasmRawCallbacks(
      makeHostCallbacks({
        chain: {
          async connect() {
            return {
              send() {},
              responses: () => ({
                [Symbol.asyncIterator]: () => ({
                  next: () => next.promise,
                  async return() {
                    returns += 1;
                    return { done: true, value: undefined };
                  },
                }),
              }),
              close() {
                closes += 1;
              },
            };
          },
        },
      }),
    );
    const received: string[] = [];
    const connection = await raw.chainConnect(GENESIS, (response) =>
      received.push(response),
    );
    connection!.close();
    connection!.close();
    next.resolve({ done: false, value: "late response" });
    await settle();
    expect(received).toEqual([]);
    expect(closes).toBe(1);
    expect(returns).toBe(1);
  });

  it("distinguishes a confirmed empty contact audience from a missing picker", async () => {
    const product = ProductContext.enc({
      productId: asProductId("seity.dot"),
      executionKind: "App",
    });
    const selected = [`0x${"a1".repeat(32)}` as const];
    const selection = ContactSelection.enc({ selected });
    const lookup = {
      async contacts() {
        return { accounts: [] };
      },
    };
    const legacy = createWasmRawCallbacks({
      ...makeHostCallbacks(),
      contacts: lookup,
    });
    const host = createWasmRawCallbacks({
      ...makeHostCallbacks(),
      contacts: {
        ...lookup,
        async pickContacts(_product, initial) {
          expect(initial.selected).toEqual(selected);
          return { tag: "Picked", value: { accounts: [] } };
        },
      },
    });

    expect(
      HostContactsPick.dec(await legacy.pickContacts!(product, selection)),
    ).toEqual({ tag: "Unsupported" });
    expect(
      HostContactsPick.dec(await host.pickContacts!(product, selection)),
    ).toEqual({ tag: "Picked", value: { accounts: [] } });
  });

  describe("contact profile presentation", () => {
    const product = {
      productId: asProductId("egui-chat.dot"),
      executionKind: "App" as const,
    };
    const productBytes = ProductContext.enc(product);
    const shared = {
      reference: "seity-contacts:v1:ab",
      sharedAt: 1_700_000_000_500n,
    };
    const presented = {
      shared,
      peerIdentity: new Uint8Array(32).fill(0xa1),
      username: "alice.01",
    };
    const empty = { ...presented, shared: undefined };

    it("presents an empty profile even when the host cannot place avatars", async () => {
      const profile = {
        presentations: [] as PresentedContactProfile[],
        async presentProfile() {
          throw new Error("Contact presentation must not use the fallback");
        },
        async presentContactProfile(
          context: ProductContext,
          contact: PresentedContactProfile,
        ) {
          expect(context).toEqual(product);
          this.presentations.push(contact);
        },
      };
      const raw = createWasmRawCallbacks({
        ...makeHostCallbacks(),
        profile,
      });
      await raw.presentContactProfile!(
        productBytes,
        PresentedContactProfile.enc(presented),
      );
      await raw.presentContactProfile!(
        productBytes,
        PresentedContactProfile.enc(empty),
      );
      expect(profile.presentations).toEqual([presented, empty]);
    });

    it("falls back to a shared reference on legacy hosts, without inventing one", async () => {
      const overlayFailure = new Error("Contact overlay is unavailable");
      const profile = {
        references: [] as string[],
        async presentProfile(
          context: ProductContext,
          request: { reference: string },
        ) {
          expect(context).toEqual(product);
          this.references.push(request.reference);
        },
        overlayFailure,
        async placeContactAvatars() {
          throw this.overlayFailure;
        },
      };
      const raw = createWasmRawCallbacks({
        ...makeHostCallbacks(),
        profile,
      });
      await raw.presentContactProfile!(
        productBytes,
        PresentedContactProfile.enc(presented),
      );
      await expect(
        raw.presentContactProfile!(
          productBytes,
          PresentedContactProfile.enc(empty),
        ),
      ).rejects.toThrow("Contact profile feedback is unavailable");
      expect(profile.references).toEqual([shared.reference]);
      await expect(
        raw.placeContactAvatars!(
          productBytes,
          PlacedAvatars.enc({
            surfaceWidth: 640,
            surfaceHeight: 480,
            avatars: [],
          }),
        ),
      ).rejects.toBe(overlayFailure);
    });
  });
});

describe("ProductContext codec", () => {
  // Mirror of the Rust test
  // `product_context_encoding_matches_the_generated_host_codec` in
  // `rust/crates/truapi/src/platform.rs`, which pins these same bytes
  // through `parity-scale-codec`. Both halves must be edited together: a
  // ProductContext travels the wasm callback boundary encoded in Rust and
  // decoded here.
  it("product context encoding matches the Rust platform codec", () => {
    expect([...ExecutableKind.enc("App")]).toEqual([0]);
    expect([...ExecutableKind.enc("Widget")]).toEqual([1]);
    expect([...ExecutableKind.enc("Worker")]).toEqual([2]);

    const context = {
      productId: asProductId("app.dot"),
      executionKind: "Worker",
    } as const;
    expect([...ProductContext.enc(context)]).toEqual([
      28,
      ...new TextEncoder().encode("app.dot"),
      2,
    ]);
    expect(ProductContext.dec(ProductContext.enc(context))).toEqual(context);
  });
});
