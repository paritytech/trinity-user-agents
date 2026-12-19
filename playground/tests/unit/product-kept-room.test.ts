import { describe, expect, test } from "bun:test";
import { errAsync, okAsync } from "neverthrow";
import { bytesToHex } from "@parity/truapi/scale";
import type {
  ChatFeedUpdate,
  ChatMessage,
  ChatRoomPreview,
  ProductChatUserActionRequest,
} from "@parity/truapi";
import {
  PRODUCT_KEPT_ROOM_SOURCE,
  PRODUCT_SENT_STORAGE_KEY,
  ProductKeptRoom,
  type ProductKeptChat,
} from "../../worker/product-kept-room";
import { SENT_IDS_KEPT, type SentStorage } from "../../worker/sent-ids";
import { parsePeerEvent, peerChannel } from "../../worker/relay-peer-link";
import {
  PEER,
  PEER_TEXT_MAX_BYTES,
  SENT_STORAGE_KEY,
  USER_ACTIONS_ROOM_SOURCE,
  type PeerEvent,
  type PeerLink,
} from "../../worker/user-actions-room";

const ROOM = "room-the-product-keeps";

/**
 * One device whose host shows a room the product keeps: it records the room it
 * was asked for, the feed updates it showed and the previews it drew. The test
 * plays the user of the device through `act` and the host's screen through
 * `page`.
 */
class Device {
  readonly feed: ChatFeedUpdate[] = [];
  readonly previews: ChatRoomPreview[] = [];
  readonly created: { roomIdSource: string; config: unknown }[] = [];
  keepsProductRooms = true;
  room: ProductKeptRoom | undefined;
  /** Product-scoped storage that, like the host's, outlives a worker. */
  readonly stored = new Map<string, string>();

  chat(): ProductKeptChat {
    const chat = {
      createRoom: (request: { roomIdSource: string; config: unknown }) => {
        this.created.push(request);
        return this.keepsProductRooms
          ? okAsync({ status: "New" as const, roomId: ROOM })
          : errAsync({
              tag: "Domain" as const,
              value: {
                tag: "V2" as const,
                value: { tag: "UnsupportedConfig" as const },
              },
            });
      },
      onUserAction: () => ({ unsubscribe() {} }),
      onMessagesQuery: () => ({ unsubscribe() {} }),
      updateFeed: (request: { update: ChatFeedUpdate }) => {
        this.feed.push(request.update);
        return okAsync<undefined, never>(undefined);
      },
      setRoomPreview: (request: { preview: ChatRoomPreview }) => {
        this.previews.push(request.preview);
        return okAsync<undefined, never>(undefined);
      },
    };
    return chat as unknown as ProductKeptChat;
  }

  storage(): SentStorage {
    const storage = {
      read: ({ key }: { key: string }) =>
        okAsync({ value: this.stored.get(key) }),
      write: ({ key, value }: { key: string; value: string }) => {
        this.stored.set(key, value);
        return okAsync<undefined, never>(undefined);
      },
    };
    return storage as unknown as SentStorage;
  }

  /** Start a worker, as the host does after the app or the worker restarts. */
  async start(peer: PeerLink) {
    this.room = new ProductKeptRoom({
      chat: this.chat(),
      peer,
      storage: this.storage(),
    });
    return this.room.start();
  }

  act(action: ProductChatUserActionRequest["action"]) {
    return this.room!.answer({ roomId: ROOM, action });
  }

  async history(): Promise<ChatMessage[]> {
    const page = await this.room!.page({
      roomId: ROOM,
      anchor: { tag: "Before", value: {} },
      pageSize: 100,
    });
    return page._unsafeUnwrap().messages;
  }
}

/** Two links joined to each other, as the relay joins two devices. */
function linkedPair(): {
  links: [PeerLink, PeerLink];
  deliver: () => Promise<void>;
  pending: () => number;
  up: { value: boolean };
} {
  const sides: ((event: PeerEvent) => void)[] = [() => {}, () => {}];
  const queue: [number, PeerEvent][] = [];
  const up = { value: true };
  const link = (side: 0 | 1): PeerLink => ({
    send: async (event) => {
      if (!up.value) throw new Error("relay down");
      queue.push([1 - side, parsePeerEvent(JSON.stringify(event))!]);
    },
    onEvent: (handler) => {
      sides[side] = handler;
    },
  });
  return {
    links: [link(0), link(1)],
    up,
    pending: () => queue.length,
    deliver: async () => {
      while (queue.length > 0) {
        const [side, event] = queue.shift()!;
        sides[side](event);
        await new Promise((resolve) => setTimeout(resolve, 0));
      }
    },
  };
}

const text = (value: string) => ({
  tag: "Text" as const,
  value: { text: value },
});

const newMessage = (messageId: string, value: string, replyTo?: string) => ({
  tag: "NewMessage" as const,
  value: { body: text(value), replyTo, messageId, timestamp: 5n },
});

async function conversation() {
  const [alice, bob] = [new Device(), new Device()];
  const pair = linkedPair();
  expect(await alice.start(pair.links[0])).toBe("started");
  expect(await bob.start(pair.links[1])).toBe("started");
  return { alice, bob, pair };
}

describe("ProductKeptRoom", () => {
  test("two devices keep one conversation under the ids their hosts chose", async () => {
    const { alice, bob, pair } = await conversation();

    const created = await alice.act(newMessage("a1", "hi"));
    await pair.deliver();
    await bob.act({ tag: "Seen", value: { messageId: "a1" } });
    await bob.act(newMessage("b1", "hello", "a1"));
    await pair.deliver();
    await alice.act({
      tag: "EditMessage",
      value: { messageId: "a1", body: text("hi there") },
    });
    await alice.act({
      tag: "ReactionPlaced",
      value: { messageId: "b1", emoji: "👍" },
    });
    await pair.deliver();

    // The product keeps the message it created under the host's id and
    // answers it, so the host shows it at once.
    expect(created._unsafeUnwrap()).toEqual({
      tag: "MessageCreated",
      value: {
        messageId: "a1",
        origin: { participantId: "user" },
        timestamp: 5n,
        body: text("hi"),
        status: "Sent",
        reply: undefined,
        reactions: [],
        request: false,
      },
    });
    const [first, reply] = await alice.history();
    expect([first.messageId, first.status, first.body, first.editedAt]).toEqual(
      ["a1", "Read", text("hi there"), expect.any(BigInt)],
    );
    expect([reply.messageId, reply.origin.participantId, reply.reply]).toEqual([
      "b1",
      PEER,
      { messageId: "a1" },
    ]);
    expect(reply.reactions).toEqual([
      { emoji: "👍", count: 1, reactedByUser: true, unseen: false },
    ]);
    // Each device shows what the other did with feed updates; receipts come
    // only from the device that has the message.
    expect(alice.feed.map((update) => update.tag)).toEqual([
      "StatusChanged",
      "StatusChanged",
      "New",
    ]);
    expect(bob.feed.map((update) => update.tag)).toEqual([
      "New",
      "StatusChanged",
      "Edited",
      "ReactionPlaced",
    ]);
    expect((await bob.history()).map((message) => message.messageId)).toEqual([
      "a1",
      "b1",
    ]);
  });

  test("pages walk the history from the newest message, and a deleted message moves no cursor", async () => {
    const { alice, pair } = await conversation();
    for (const id of ["a1", "a2", "a3", "a4", "a5"])
      await alice.act(newMessage(id, id));
    await pair.deliver();
    const page = (anchor: {
      tag: "Before" | "After";
      value: { cursor?: string };
    }) =>
      alice.room!.page({ roomId: ROOM, anchor, pageSize: 2 }).then((answer) => {
        const { messages, next } = answer._unsafeUnwrap();
        return { ids: messages.map((message) => message.messageId), next };
      });

    const newest = await page({ tag: "Before", value: {} });
    expect(newest.ids).toEqual(["a4", "a5"]);
    await alice.act({ tag: "DeleteMessage", value: { messageId: "a3" } });
    const older = await page({ tag: "Before", value: { cursor: newest.next } });
    expect(older.ids).toEqual(["a1", "a2"]);
    expect(older.next).toBeUndefined();
    const oldest = await page({ tag: "After", value: {} });
    expect(oldest.ids).toEqual(["a1", "a2"]);
    expect(
      (await page({ tag: "After", value: { cursor: oldest.next } })).ids,
    ).toEqual(["a4", "a5"]);
    const elsewhere = await alice.room!.page({
      roomId: "another-room",
      anchor: { tag: "Before", value: {} },
      pageSize: 2,
    });
    expect(elsewhere._unsafeUnwrapErr()).toEqual({
      tag: "Domain",
      value: { tag: "V2", value: "UnknownRoom" },
    });
  });

  test("the other person changes only their own messages and receipts only the user's", async () => {
    const { alice, bob, pair } = await conversation();
    await alice.act(newMessage("a1", "mine"));
    await pair.deliver();
    await bob.act(newMessage("b1", "theirs"));
    await pair.deliver();
    const before = structuredClone(await alice.history());

    // Events a device could only make up: an edit and a delete of a message
    // of the user, and a receipt for the other person's own message.
    const forged: PeerEvent[] = [
      { kind: "edit", messageId: "a1", text: "forged", at: 9 },
      { kind: "delete", messageId: "a1" },
      { kind: "status", messageId: "b1", status: "Read" },
    ];
    const shownBefore = alice.feed.length;
    for (const event of forged) await pair.links[1].send(event);
    await pair.deliver();

    expect(await alice.history()).toEqual(before);
    expect(alice.feed.length).toBe(shownBefore);
    const edited = await bob.act({
      tag: "EditMessage",
      value: { messageId: "a1", body: text("x") },
    });
    expect(edited._unsafeUnwrapErr()).toEqual({
      tag: "Domain",
      value: { tag: "V2", value: { tag: "NotAvailable" } },
    });
  });

  test("a link that is down leaves a message open, and the host asking again gets the kept one", async () => {
    // Nothing reached the other device, so the message stays open for the
    // host to send again under its id; a reaction has no id, so it is
    // refused and the host undoes it.
    const { alice, bob, pair } = await conversation();
    pair.up.value = false;
    const open = await alice.act(newMessage("a1", "hi"));
    expect(open._unsafeUnwrapErr()).toEqual({
      tag: "HostFailure",
      value: { reason: "The other device is not reachable." },
    });
    expect(await alice.history()).toEqual([]);

    pair.up.value = true;
    const sent = await alice.act(newMessage("a1", "hi"));
    const again = await alice.act(newMessage("a1", "hi"));
    pair.up.value = false;
    const reaction = await alice.act({
      tag: "ReactionPlaced",
      value: { messageId: "a1", emoji: "👍" },
    });
    pair.up.value = true;
    await pair.deliver();
    expect(again._unsafeUnwrap()).toEqual(sent._unsafeUnwrap());
    expect(reaction._unsafeUnwrapErr()).toEqual({
      tag: "Domain",
      value: {
        tag: "V2",
        value: {
          tag: "Rejected",
          value: { reason: "The other device is not reachable." },
        },
      },
    });
    expect(bob.feed.filter((update) => update.tag === "New")).toHaveLength(1);
  });

  test("a message too long for the other device is refused for good", async () => {
    const { alice, pair } = await conversation();

    const refused = await alice.act(
      newMessage("a1", "é".repeat(PEER_TEXT_MAX_BYTES / 2 + 1)),
    );

    expect(refused._unsafeUnwrapErr()).toEqual({
      tag: "Domain",
      value: {
        tag: "V2",
        value: {
          tag: "Rejected",
          value: { reason: "The message is too long for the other device." },
        },
      },
    });
    expect([await alice.history(), pair.pending()]).toEqual([[], 0]);
  });

  test("a repeat after a worker restart is kept again, not handed on twice and not lost", async () => {
    // The host did not get the first answer, and the worker stopped with the
    // history in memory. Answering from the remembered id alone would tell
    // the host the product has a message it no longer has.
    const { alice, bob, pair } = await conversation();
    const first = await alice.act(newMessage("a1", "hi"));
    await pair.deliver();

    await alice.start(pair.links[0]);
    const repeated = await alice.act(newMessage("a1", "hi"));
    const handed = pair.pending();

    expect(repeated._unsafeUnwrap()).toEqual(first._unsafeUnwrap());
    expect((await alice.history()).map((message) => message.messageId)).toEqual(
      ["a1"],
    );
    expect(handed).toBe(0);
    expect(bob.feed.filter((update) => update.tag === "New")).toHaveLength(1);
  });

  test("a repeat of a message the user deleted does not bring it back", async () => {
    const { alice, pair } = await conversation();
    await alice.act(newMessage("a1", "hi"));
    await alice.act({ tag: "DeleteMessage", value: { messageId: "a1" } });

    const repeated = await alice.act(newMessage("a1", "hi"));
    await pair.deliver();

    expect(repeated._unsafeUnwrap()).toEqual({ tag: "Acknowledged" });
    expect(await alice.history()).toEqual([]);
  });

  test("neither a host retry nor a replay from the peer restores a deletion after restart", async () => {
    const { alice, bob, pair } = await conversation();
    await alice.act(newMessage("a1", "hi"));
    await pair.deliver();
    await alice.act({ tag: "DeleteMessage", value: { messageId: "a1" } });
    await pair.deliver();
    const shown = bob.feed.length;

    await alice.start(pair.links[0]);
    await bob.start(pair.links[1]);
    const repeated = await alice.act(newMessage("a1", "hi"));
    expect(repeated._unsafeUnwrap()).toEqual({ tag: "Acknowledged" });
    expect(pair.pending()).toBe(0);
    await pair.links[0].send({
      kind: "message",
      messageId: "a1",
      text: "hi",
      at: 5,
    });
    await pair.deliver();

    expect(await alice.history()).toEqual([]);
    expect(await bob.history()).toEqual([]);
    expect(bob.feed).toHaveLength(shown);
  });

  test("the guard forgets a deletion outside its bounded history", async () => {
    const { alice, pair } = await conversation();
    for (let index = 0; index <= SENT_IDS_KEPT; index++) {
      const messageId = `m${index}`;
      await alice.act(newMessage(messageId, "hi"));
      await alice.act({ tag: "DeleteMessage", value: { messageId } });
    }
    await alice.start(pair.links[0]);
    await alice.act(newMessage("m0", "hi"));
    await alice.act(newMessage("m1", "hi"));
    expect((await alice.history()).map((message) => message.messageId)).toEqual([
      "m0",
    ]);
  });

  test("a message the other device holds already gets its receipt again", async () => {
    // A repeat reaches the other device when the first worker could not keep
    // the id; its first receipt may be what got lost.
    const [alice, bob] = [new Device(), new Device()];
    const pair = linkedPair();
    const fromBob: PeerEvent[] = [];
    await alice.start(pair.links[0]);
    await bob.start({
      send: (event) => {
        fromBob.push(event);
        return pair.links[1].send(event);
      },
      onEvent: (handler) => pair.links[1].onEvent(handler),
    });
    await alice.act(newMessage("a1", "hi"));
    await pair.links[0].send({
      kind: "message",
      messageId: "a1",
      text: "hi",
      at: 5,
    });
    await pair.deliver();

    expect(bob.feed.filter((update) => update.tag === "New")).toHaveLength(1);
    expect(fromBob).toEqual([
      { kind: "status", messageId: "a1", status: "Delivered" },
      { kind: "status", messageId: "a1", status: "Delivered" },
    ]);
  });

  test("the two room modes keep their ids under their own keys", async () => {
    const { alice } = await conversation();

    await alice.act(newMessage("a1", "hi"));

    expect([...alice.stored.keys()]).toEqual([PRODUCT_SENT_STORAGE_KEY]);
    expect(PRODUCT_SENT_STORAGE_KEY).not.toBe(SENT_STORAGE_KEY);
    expect(alice.stored.get(PRODUCT_SENT_STORAGE_KEY)).toBe(
      bytesToHex(
        new TextEncoder().encode(
          JSON.stringify({ roomId: ROOM, sent: ["a1"] }),
        ),
      ),
    );
  });

  test("the chat list shows the newest message and what the user has not seen, as the product keeps them", async () => {
    const { alice, bob, pair } = await conversation();
    await alice.act(newMessage("a1", "hi"));
    await pair.deliver();
    await bob.act(newMessage("b1", "hello"));
    await bob.act({
      tag: "ReactionPlaced",
      value: { messageId: "a1", emoji: "👍" },
    });
    await pair.deliver();
    const unread = alice.previews.at(-1);
    await alice.act({ tag: "Seen", value: { messageId: "b1" } });
    const seen = alice.previews.at(-1);

    const line = (preview: ChatRoomPreview | undefined) => ({
      newest: preview?.lastMessage?.messageId,
      badge: preview?.badge,
      unseenReactions: preview?.unseenReactions,
    });
    const badge = (count: number) => ({
      tag: "UnreadCount",
      value: { count },
    });
    expect([line(unread), line(seen)]).toEqual([
      { newest: "b1", badge: badge(1), unseenReactions: 1 },
      { newest: "b1", badge: badge(0), unseenReactions: 0 },
    ]);
    expect(line(bob.previews.at(-1))).toEqual({
      newest: "b1",
      badge: badge(1),
      unseenReactions: 0,
    });
  });

  test("a host that does not show product rooms gets no host-stored room instead", async () => {
    const alice = new Device();
    alice.keepsProductRooms = false;

    expect(await alice.start(linkedPair().links[0])).toBe("unsupported");
    expect(alice.created).toEqual([
      expect.objectContaining({
        roomIdSource: PRODUCT_KEPT_ROOM_SOURCE,
        config: { productSource: true, reactionDetails: false },
      }),
    ]);
  });

  test("the two kinds of conversation room talk on different relay channels", () => {
    const relay = "ws://127.0.0.1:9977/lab";
    expect([peerChannel(relay, "host"), peerChannel(relay, "product")]).toEqual(
      [relay, "ws://127.0.0.1:9977/lab/product"],
    );
    expect(PRODUCT_KEPT_ROOM_SOURCE.startsWith(USER_ACTIONS_ROOM_SOURCE)).toBe(
      true,
    );
    expect(parsePeerEvent('{"kind":"delete","messageId":"a1"}')).toEqual({
      kind: "delete",
      messageId: "a1",
    });
  });
});
