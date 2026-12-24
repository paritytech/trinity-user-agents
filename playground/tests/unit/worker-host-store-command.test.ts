import { expect, mock, test } from "bun:test";
import { okAsync } from "neverthrow";
import type {
  HostChatActionSubscribeItem,
  HostChatCreateRoomRequest,
  HostChatListSubscribeItem,
  HostChatPostMessageRequest,
  HostPocketListSubscribeItem,
  HostRendererActionSubscribeItem,
  Observer,
  ProductRendererRenderRequest,
  RendererNode,
  TrUApiClient,
} from "@parity/truapi";
import {
  HOST_STORE_COMMAND,
  HOST_STORE_FOOTER_TEXT,
  HOST_STORE_FOOTER_TYPE,
  HOST_STORE_TEST_ROOM,
} from "../../worker/host-store-test";

const OBSERVABLE_INTEROP: symbol | string =
  (typeof Symbol === "function" &&
    (Symbol as { observable?: symbol }).observable) ||
  "@@observable";

function fakeObservable<Item>() {
  const observers = new Set<Partial<Observer<Item>>>();
  let latest: { value: Item } | undefined;
  const observable = {
    subscribe(observer: Partial<Observer<Item>> = {}) {
      observers.add(observer);
      if (latest) observer.next?.(latest.value);
      return {
        unsubscribe: () => observers.delete(observer),
        subscriptionId: "fake-subscription",
      };
    },
    [OBSERVABLE_INTEROP as typeof Symbol.observable]() {
      return observable;
    },
  };
  return {
    observable,
    emit(value: Item): void {
      latest = { value };
      for (const observer of observers) observer.next?.(value);
    },
  };
}

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

/**
 * The worker starts its diagnosis on its own, but the host-store scenario
 * writes only for its command in the Playground room, and the host can draw
 * the scenario's footer card without any write.
 */
test("the host store scenario writes nothing on startup and answers only the control chat", async () => {
  const chatActions = fakeObservable<HostChatActionSubscribeItem>();
  const chatRooms = fakeObservable<HostChatListSubscribeItem>();
  const createdSources: string[] = [];
  const footers: unknown[] = [];
  const posts: HostChatPostMessageRequest[] = [];
  const existing = new Set<string>();
  let onRender:
    | ((
        request: ProductRendererRenderRequest,
        send: (node: RendererNode) => void,
        interrupt: (reason?: unknown) => void,
      ) => (() => void) | void)
    | undefined;

  const client = {
    chat: {
      createRoom(request: HostChatCreateRoomRequest) {
        createdSources.push(request.roomIdSource);
        const roomId = `room-of-${request.roomIdSource}`;
        const status = existing.has(roomId) ? "Exists" : "New";
        existing.add(roomId);
        chatRooms.emit({
          rooms: [...existing].map((id) => ({
            roomId: id,
            participatingAs: "RoomHost" as const,
          })),
        });
        return okAsync({ status, roomId });
      },
      registerBot: () => okAsync({ status: "New" }),
      listSubscribe: () => chatRooms.observable,
      setRoomFooter(request: unknown) {
        footers.push(request);
        return okAsync(undefined);
      },
      setRoomMetadata: () => okAsync(undefined),
      setRoomPreview: () => okAsync(undefined),
      updateFeed: () => okAsync(undefined),
      deleteRoom: () => okAsync(undefined),
      postMessage(request: HostChatPostMessageRequest) {
        posts.push(request);
        return okAsync({ messageId: `message-${posts.length}` });
      },
      actionSubscribe: () => chatActions.observable,
    },
    renderer: {
      onRender(handler: typeof onRender) {
        onRender = handler;
        return { unsubscribe() {} };
      },
      actionSubscribe: () =>
        fakeObservable<HostRendererActionSubscribeItem>().observable,
    },
    pocket: {
      listSubscribe: () =>
        fakeObservable<HostPocketListSubscribeItem>().observable,
    },
    localStorage: {
      read: () => okAsync({ value: undefined }),
      write: () => okAsync(undefined),
      clear: () => okAsync(undefined),
    },
  };

  mock.module("@parity/truapi/sandbox", () => ({
    getClientSync: () => client as unknown as TrUApiClient,
  }));
  // Its own module instance: bun shares the module cache between test files,
  // and the diagnosis test imports the worker with its own client.
  const isolatedWorker = "../../worker/index.ts?host-store-command";
  await import(isolatedWorker);

  const controlRoom = "room-of-truapi-playground";
  expect(createdSources).not.toContain(HOST_STORE_TEST_ROOM.source);
  expect(JSON.stringify(footers)).not.toContain(HOST_STORE_FOOTER_TYPE);
  const startupPosts = posts.length;

  const command = (roomId: string) =>
    chatActions.emit({
      roomId,
      peer: "tester",
      payload: {
        tag: "MessagePosted",
        value: { tag: "Text", value: { text: `${HOST_STORE_COMMAND} setup` } },
      },
    });

  command("room-of-some-other-room");
  await settle();
  expect(createdSources).not.toContain(HOST_STORE_TEST_ROOM.source);
  expect(posts.length).toBe(startupPosts);

  command(controlRoom);
  await settle();
  expect(createdSources).toContain(HOST_STORE_TEST_ROOM.source);
  const reply = posts.at(-1);
  expect(reply?.roomId).toBe(controlRoom);
  expect(JSON.stringify(reply?.payload)).toContain("✅ setup · host accepted");

  const drawn: RendererNode[] = [];
  onRender?.(
    {
      context: {
        tag: "ChatRoomFooter",
        value: {
          roomId: `room-of-${HOST_STORE_TEST_ROOM.source}`,
          messageType: HOST_STORE_FOOTER_TYPE,
        },
      },
      payload: "0x01",
    },
    (node) => drawn.push(node),
    () => {},
  );
  expect(JSON.stringify(drawn)).toContain(HOST_STORE_FOOTER_TEXT);
});
