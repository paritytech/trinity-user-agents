import { describe, expect, it } from "bun:test";
import { asProductId } from "@parity/truapi";
import type { ProductContext } from "./generated/host-callbacks.js";

import {
  createWorkerCallbacks,
  startHostSubscription,
} from "./generated/worker-callbacks.js";
import type { WorkerCallbackBridge } from "./generated/worker-callbacks.js";

// The worker proxies an optional capability only when the main thread reports
// the host serves it, so the core sees the same capability set on both sides of
// the boundary. Without that gate a worker host would always look chat-capable
// and the core would route chat calls at a host that cannot answer them.

function stubBridge() {
  const requests: { name: string; args: readonly unknown[] }[] = [];
  const subscriptions: { name: string; payload: unknown }[] = [];
  const bridge: WorkerCallbackBridge = {
    callbackRequest: async (name: string, args: readonly unknown[]) => {
      requests.push({ name, args });
      return new Uint8Array();
    },
    startSubscription: (name: string, payload: unknown) => {
      subscriptions.push({ name, payload });
      return () => {};
    },
    chainConnect: async () => null,
  };
  return { requests, subscriptions, bridge };
}

describe("worker callbacks", () => {
  it("omits the chat proxies when no chat capability is reported", () => {
    const { bridge } = stubBridge();

    const callbacks = createWorkerCallbacks(bridge);

    expect(callbacks.createChatRoom).toBeUndefined();
    expect(callbacks.postChatMessage).toBeUndefined();
    expect(callbacks.subscribeChatRooms).toBeUndefined();
    expect(callbacks.subscribeTheme).toBeDefined();
  });

  it("proxies chat through the bridge when the capability is reported", async () => {
    const { bridge, requests, subscriptions } = stubBridge();

    const callbacks = createWorkerCallbacks(bridge, { chat: true });

    const product: ProductContext = {
      productId: asProductId("chat.dot"),
      executionKind: "Worker",
    };
    await callbacks.createChatRoom!(product, "0x01", {
      roomIdSource: "support",
      name: "Support",
      config: { productSource: false, reactionDetails: false },
    });
    callbacks.subscribeChatRooms!(
      product,
      () => {},
      () => {},
    );

    expect(requests.map((r) => r.name)).toContain("createChatRoom");
    expect(subscriptions).toEqual([
      { name: "subscribeChatRooms", payload: product },
    ]);
  });

  it("starts no chat room subscription when chat is absent", () => {
    const { bridge, subscriptions } = stubBridge();
    const callbacks = createWorkerCallbacks(bridge);

    const stop = startHostSubscription(
      callbacks,
      "subscribeChatRooms",
      { productId: asProductId("chat.dot"), executionKind: "Worker" },
      () => {},
      () => {},
    );

    expect(stop).toBeUndefined();
    expect(subscriptions).toEqual([]);
  });

  it("omits the pocket proxies when no pocket capability is reported", () => {
    const { bridge } = stubBridge();

    const callbacks = createWorkerCallbacks(bridge);

    expect(callbacks.subscribePocketCards).toBeUndefined();
    expect(callbacks.removePocketCard).toBeUndefined();
  });

  it("proxies pocket through the bridge when the capability is reported", async () => {
    const { bridge, requests, subscriptions } = stubBridge();

    const callbacks = createWorkerCallbacks(bridge, { pocket: true });

    const product: ProductContext = {
      productId: asProductId("chat.dot"),
      executionKind: "Worker",
    };
    await callbacks.removePocketCard!(product, { cardId: "card" });
    callbacks.subscribePocketCards!(
      product,
      () => {},
      () => {},
    );

    expect(requests.map((r) => r.name)).toContain("removePocketCard");
    expect(subscriptions).toEqual([
      { name: "subscribePocketCards", payload: product },
    ]);
  });
});
