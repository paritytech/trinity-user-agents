// Copyright 2026 Parity Technologies (UK) Ltd.
// SPDX-License-Identifier: MIT

// The storage contracts of the typed callbacks: core slots must never merge,
// and forgetting one product must leave every other product's values alone.

import { describe, it, expect } from "bun:test";
import { asProductId } from "@parity/truapi";

import { coreSlot, createHostCallbacks } from "../src/callbacks.js";
import { createChainPool } from "../src/chain-pool.js";
import { InMemoryKeyValueStore } from "../src/kv.js";
import type { HostPresenter } from "../src/presenter.js";
import type { ConfirmRequest } from "../src/reviews.js";

const silentPresenter: HostPresenter = {
  authStateChanged() {},
  async confirm() {
    return false;
  },
  notify() {},
  openUrl() {},
  dispose() {},
};

describe("coreSlot", () => {
  it("As a CLI user, my answers to two permissions of one product are stored apart", () => {
    // Given
    // A shared slot would let the answer to one permission stand for the other.
    const camera = coreSlot({
      tag: "PermissionAuthorization",
      value: { scope: "app.dot", request: { tag: "Device", value: "Camera" } },
    });
    const microphone = coreSlot({
      tag: "PermissionAuthorization",
      value: {
        scope: "app.dot",
        request: { tag: "Device", value: "Microphone" },
      },
    });

    // Then
    expect(camera).not.toBe(microphone);
  });

  it("As a paired CLI user, my session stays in the slot it was written to", () => {
    // Given
    // The session slot is its bare tag, independent of how the core encodes
    // keys, so an engine upgrade cannot orphan a paired session.
    expect(coreSlot({ tag: "AuthSession" })).toBe("AuthSession");
  });
});

/** Typed callbacks over in-memory stores, with no chains. */
function callbacksWith(
  overrides: Partial<Parameters<typeof createHostCallbacks>[0]> = {},
) {
  return createHostCallbacks({
    coreStore: new InMemoryKeyValueStore(),
    productStore: new InMemoryKeyValueStore(),
    pool: createChainPool({ endpoints: {} }),
    presenter: silentPresenter,
    endpoints: {},
    extensionVersions: { chains: [] },
    theme: "Dark",
    locale: "en",
    onAuthState() {},
    ...overrides,
  });
}

const APP = {
  productId: asProductId("app.dot"),
  executionKind: "App" as const,
};

describe("permissions.remotePermission", () => {
  it("As a CLI user, the Bulletin upload permission tells me what my phone does and does not see", async () => {
    // Given
    // The core signs each upload with the app's allowance key and raises no
    // review for it; the phone is asked only for the allowance itself. A
    // prompt that promised a phone checkpoint would make this answer look
    // less final than it is.
    const asked: ConfirmRequest[] = [];
    const callbacks = callbacksWith({
      presenter: {
        ...silentPresenter,
        async confirmPermission(request) {
          asked.push(request);
          return "AllowOnce";
        },
      },
    });

    // When
    await callbacks.permissions.remotePermission(APP, {
      permission: { tag: "PreimageSubmit" },
    });

    // Then
    const [request] = asked;
    expect(request?.phoneVerifies).toBe(false);
    expect(request?.phoneNote).toMatch(/not shown on your phone/i);
    expect(request?.phoneNote).toMatch(/set up or renew .*allowance/i);
    expect(request?.phoneNote).toMatch(/once covers one upload/i);
    expect(request?.phoneNote).toMatch(/always covers every later upload/i);
  });
});

describe("permissions with a yes/no presenter", () => {
  it("As a CLI user of a yes/no presenter, my yes grants once and my no stores nothing", async () => {
    // Given
    // Such a presenter cannot say "always" or "never", and its no cannot be
    // told from a prompt it could not show, so it must never leave a lasting
    // answer behind.
    const answers = [true, false];
    const callbacks = callbacksWith({
      presenter: {
        ...silentPresenter,
        async confirm() {
          return answers.shift() ?? false;
        },
      },
    });

    // Then
    expect(await callbacks.permissions.devicePermission(APP, "Camera")).toBe(
      "AllowOnce",
    );
    await expect(
      callbacks.permissions.devicePermission(APP, "Camera"),
    ).rejects.toThrow("nothing stored");
  });
});

describe("extrinsicVersion.transactionExtensionVersions", () => {
  it("As the core, I build V5 transactions for exactly the chains the host was configured with", async () => {
    // Given
    const extensionVersions = {
      chains: [
        { genesisHash: `0x${"ab".repeat(32)}` as const, extensionVersion: 1 },
      ],
    };
    const callbacks = callbacksWith({ extensionVersions });

    // Then
    expect(
      await callbacks.extrinsicVersion.transactionExtensionVersions(),
    ).toEqual(extensionVersions);
  });
});

describe("productStorage.clearProduct", () => {
  it("As a product, my values are forgotten while another product's are kept, and my subscription sees them go", async () => {
    // Given
    const productStore = new InMemoryKeyValueStore();
    const callbacks = callbacksWith({ productStore });
    // The byte length in the prefix is what keeps `game.dot` from matching
    // the keys of `game.dotx`.
    const forgotten = "truapi:product-storage:v1:8:game.dot:score";
    const kept = "truapi:product-storage:v1:9:game.dotx:score";
    await callbacks.productStorage.write(forgotten, new Uint8Array([1]));
    await callbacks.productStorage.write(kept, new Uint8Array([2]));
    const subscription = callbacks.productStorage
      .subscribeStorage(forgotten)
      [Symbol.asyncIterator]();
    const current = await subscription.next();

    // When
    await callbacks.productStorage.clearProduct(asProductId("game.dot"));

    // Then
    const after = await subscription.next();
    expect({
      current: current.value?.isOk() ? current.value.value : null,
      after: after.value?.isOk() ? after.value.value : null,
      keys: await productStore.keys(""),
    }).toEqual({
      current: { value: "0x01" },
      after: { value: undefined },
      keys: [kept],
    });
    await subscription.return?.();
  });
});
