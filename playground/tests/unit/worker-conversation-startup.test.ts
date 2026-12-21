import { expect, mock, test } from "bun:test";
import { errAsync, okAsync } from "neverthrow";
import { ReplaySubject, Subject } from "rxjs";
import type {
  HostChatCreateRoomRequest,
  HostChatListSubscribeItem,
  HostPocketListSubscribeItem,
} from "@parity/truapi";
import { USER_ACTIONS_ROOM_SOURCE } from "../../worker/user-actions-room";
import { PRODUCT_KEPT_ROOM_SOURCE } from "../../worker/product-kept-room";

for (const startup of [
  "bound",
  "pocket-first",
  "product-pocket-first",
  "unbind-at-registration",
]) {
  test(`conversation startup: ${startup}`, async () => {
    const product = startup === "product-pocket-first";
    const pocketFirst = startup.endsWith("pocket-first");
    const rooms = new ReplaySubject<HostChatListSubscribeItem>(1);
    const cards = new Subject<HostPocketListSubscribeItem>();
    const sources: string[] = [];
    const registrations: string[] = [];
    const actions = new Subject();
    const opened: string[] = [];
    let handlers = 0;
    let pageHandlers = 0;
    let active = 0;
    const relay = "ws://127.0.0.1:9977/test";
    const originalSocket = globalThis.WebSocket;
    const client = {
      chat: {
        actionSubscribe: () => actions,
        listSubscribe: () => rooms,
        createRoom({ roomIdSource: roomId }: HostChatCreateRoomRequest) {
          const status = sources.includes(roomId) ? "Exists" : "New";
          sources.push(roomId);
          rooms.next({ rooms: [{ roomId, participatingAs: "RoomHost" }] });
          return okAsync({ status, roomId });
        },
        postMessage: ({ payload }: { payload: { tag: string } }) =>
          okAsync({ messageId: payload.tag }),
        registerBot: () => okAsync({ status: "Exists" }),
        setRoomFooter: () => okAsync(undefined),
        setRoomMetadata: () => okAsync(undefined),
        setRoomPreview: () => okAsync(undefined),
        updateFeed: () => okAsync(undefined),
        deleteRoom: () => okAsync(undefined),
        onMessagesQuery() {
          pageHandlers++;
          return { unsubscribe() {} };
        },
        onUserAction() {
          handlers++;
          active++;
          return { unsubscribe: () => active-- };
        },
        registerUserActions({ roomId }: { roomId: string }) {
          if (roomId !== USER_ACTIONS_ROOM_SOURCE)
            return errAsync({ tag: "Unsupported" });
          registrations.push(roomId);
          return startup === "unbind-at-registration"
            ? errAsync({ tag: "Denied" })
            : okAsync(undefined);
        },
      },
      renderer: { onRender() {}, actionSubscribe: () => actions },
      pocket: { listSubscribe: () => cards },
    };
    mock.module("@parity/truapi/sandbox", () => ({
      getClientSync: () => client,
    }));
    Reflect.set(globalThis, "__PLAYGROUND_PEER_RELAY__", relay);
    if (product)
      Reflect.set(globalThis, "__PLAYGROUND_PEER_STORE__", "product");
    class TestSocket {
      constructor(url: string) {
        opened.push(url);
      }
    }
    Reflect.set(globalThis, "WebSocket", TestSocket);
    try {
      if (!pocketFirst) rooms.next({ rooms: [] });
      await import(`../../worker/index.ts?conversation-${startup}`);
      expect(cards.observed).toBe(true);
      if (pocketFirst) {
        expect(sources).toEqual([]);
        expect(opened).toEqual([]);
        rooms.next({ rooms: [] });
      }
      await Bun.sleep(0);
      rooms.next({ rooms: [] });
      await Bun.sleep(0);
      expect(rooms.observed).toBe(false);
      expect(sources.filter((id) => id === "truapi-playground")).toHaveLength(
        1,
      );
      const source = product
        ? PRODUCT_KEPT_ROOM_SOURCE
        : USER_ACTIONS_ROOM_SOURCE;
      expect(sources.filter((id) => id === source)).toHaveLength(1);
      expect(registrations).toEqual(product ? [] : [USER_ACTIONS_ROOM_SOURCE]);
      expect(pageHandlers).toBe(product ? 1 : 0);
      expect(handlers).toBe(1);
      const denied = startup === "unbind-at-registration";
      expect(active).toBe(denied ? 0 : 1);
      expect(opened).toEqual(
        denied ? [] : [product ? `${relay}/product` : relay],
      );
    } finally {
      Reflect.set(globalThis, "WebSocket", originalSocket);
      Reflect.deleteProperty(globalThis, "__PLAYGROUND_PEER_RELAY__");
      Reflect.deleteProperty(globalThis, "__PLAYGROUND_PEER_STORE__");
    }
  });
}
