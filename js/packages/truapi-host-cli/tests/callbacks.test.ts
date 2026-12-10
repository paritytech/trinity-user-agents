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

describe("permissions.remotePermission", () => {
  it("As a CLI user, the Bulletin upload permission tells me approval is final and never promises a phone checkpoint", async () => {
    // Given
    // Bulletin uploads sign in-core with the allowance key. Measured with the
    // phone off: phone-dependent operations time out, Bulletin writes
    // succeed. The prompt must not claim otherwise.
    const asked: ConfirmRequest[] = [];
    const callbacks = createHostCallbacks({
      coreStore: new InMemoryKeyValueStore(),
      productStore: new InMemoryKeyValueStore(),
      pool: createChainPool({ endpoints: {} }),
      presenter: {
        ...silentPresenter,
        async confirm(request) {
          asked.push(request);
          return false;
        },
      },
      endpoints: {},
      extensionVersions: { chains: [] },
      theme: "Dark",
      locale: "en",
      onAuthState() {},
    });

    // When
    await callbacks.permissions.remotePermission(
      { productId: asProductId("app.dot"), executionKind: "App" },
      { permission: { tag: "PreimageSubmit" } },
    );

    // Then
    const [request] = asked;
    expect(request?.phoneVerifies).toBe(false);
    expect(request?.phoneNote).toMatch(/final/i);
    expect(request?.phoneNote).not.toMatch(/phone/i);
  });
});

describe("productStorage.clearProduct", () => {
  it("As a product, my values are forgotten while another product's are kept, and my subscription sees them go", async () => {
    // Given
    const productStore = new InMemoryKeyValueStore();
    const callbacks = createHostCallbacks({
      coreStore: new InMemoryKeyValueStore(),
      productStore,
      pool: createChainPool({ endpoints: {} }),
      presenter: silentPresenter,
      endpoints: {},
      extensionVersions: { chains: [] },
      theme: "Dark",
      locale: "en",
      onAuthState() {},
    });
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
