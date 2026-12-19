import { describe, expect, test } from "bun:test";
import { errAsync, okAsync } from "neverthrow";
import { bytesToHex } from "@parity/truapi/scale";
import type {
  ChatFeedUpdate,
  ProductChatUserActionRequest,
} from "@parity/truapi";
import { parsePeerEvent } from "../../worker/relay-peer-link";
import {
  SENT_IDS_KEPT,
  parseSent,
  type SentStorage,
} from "../../worker/sent-ids";
import {
  PEER,
  PEER_TEXT_MAX_BYTES,
  SENT_STORAGE_KEY,
  UserActionsRoom,
  type PeerEvent,
  type PeerLink,
  type UserActionsChat,
} from "../../worker/user-actions-room";

const ROOM = "room-of-the-conversation";

/**
 * One device: a host that stores the room and records what the worker writes
 * into it. The test plays the user of the device through `act`.
 */
class Device {
  readonly feed: ChatFeedUpdate[] = [];
  registers = true;
  room: UserActionsRoom | undefined;
  /** Product-scoped storage that, like the host's, outlives a worker. */
  readonly stored = new Map<string, string>();
  storageWorks = true;

  chat(): UserActionsChat {
    const chat = {
      createRoom: () => okAsync({ status: "New" as const, roomId: ROOM }),
      registerUserActions: () =>
        this.registers
          ? okAsync<undefined, never>(undefined)
          : errAsync({ tag: "Unsupported" as const }),
      onUserAction: () => ({ unsubscribe() {} }),
      updateFeed: (request: { update: ChatFeedUpdate }) => {
        // Like the host store, the room keeps one message under each id.
        const { update } = request;
        const held = this.feed.some(
          (kept) =>
            kept.tag === "New" &&
            update.tag === "New" &&
            kept.value.messageId === update.value.messageId,
        );
        if (held) {
          return errAsync({
            tag: "Domain" as const,
            value: { tag: "V2" as const, value: "DuplicateMessage" as const },
          });
        }
        this.feed.push(update);
        return okAsync<undefined, never>(undefined);
      },
    };
    return chat as unknown as UserActionsChat;
  }

  storage(): SentStorage {
    const failure = { tag: "HostFailure" as const, value: { reason: "disk" } };
    const storage = {
      read: ({ key }: { key: string }) =>
        this.storageWorks
          ? okAsync({ value: this.stored.get(key) })
          : errAsync(failure),
      write: ({ key, value }: { key: string; value: string }) => {
        if (!this.storageWorks) return errAsync(failure);
        this.stored.set(key, value);
        return okAsync<undefined, never>(undefined);
      },
    };
    return storage as unknown as SentStorage;
  }

  /** Start a worker, as the host does after the app or the worker restarts. */
  async start(peer: PeerLink): Promise<boolean> {
    this.room = new UserActionsRoom({
      chat: this.chat(),
      peer,
      storage: this.storage(),
    });
    return this.room.start();
  }

  act(action: ProductChatUserActionRequest["action"]) {
    return this.room!.answer({ roomId: ROOM, action });
  }
}

/**
 * Two links joined to each other, as the relay joins two devices. An event
 * goes over when the test calls `deliver`, so the test sees each hop.
 */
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
      // Each event crosses the relay as JSON text.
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
        // The receiving worker writes the event, then may send a receipt.
        await new Promise((resolve) => setTimeout(resolve, 0));
      }
    },
  };
}

const text = (value: string) => ({
  tag: "Text" as const,
  value: { text: value },
});

describe("UserActionsRoom", () => {
  test("two devices keep one conversation: quote, edit, reaction, delivery and reading", async () => {
    const [alice, bob] = [new Device(), new Device()];
    const pair = linkedPair();
    expect(await alice.start(pair.links[0])).toBe(true);
    expect(await bob.start(pair.links[1])).toBe(true);

    const sent = await alice.act({
      tag: "NewMessage",
      value: {
        body: text("hi"),
        replyTo: undefined,
        messageId: "a1",
        timestamp: 5n,
      },
    });
    expect(sent.isOk()).toBe(true);
    await pair.deliver();
    await bob.act({ tag: "Seen", value: { messageId: "a1" } });
    await bob.act({
      tag: "NewMessage",
      value: {
        body: text("hello"),
        replyTo: "a1",
        messageId: "b1",
        timestamp: 6n,
      },
    });
    await alice.act({
      tag: "EditMessage",
      value: { messageId: "a1", body: text("hi there") },
    });
    await alice.act({
      tag: "ReactionPlaced",
      value: { messageId: "b1", emoji: "👍" },
    });
    await pair.deliver();

    expect(bob.feed[0]).toEqual({
      tag: "New",
      value: {
        messageId: "a1",
        origin: { participantId: PEER },
        timestamp: 5n,
        body: text("hi"),
        status: "Delivered",
        reply: undefined,
        reactions: [],
        request: false,
      },
    });
    expect(alice.feed.map((update) => update.tag)).toEqual([
      "StatusChanged",
      "StatusChanged",
      "New",
    ]);
    expect(alice.feed.slice(0, 2)).toEqual([
      { tag: "StatusChanged", value: { messageId: "a1", status: "Delivered" } },
      { tag: "StatusChanged", value: { messageId: "a1", status: "Read" } },
    ]);
    const reply = alice.feed[2] as Extract<ChatFeedUpdate, { tag: "New" }>;
    expect(reply.value.reply).toEqual({ messageId: "a1" });
    expect(bob.feed.slice(1)).toEqual([
      {
        tag: "Edited",
        value: {
          messageId: "a1",
          body: text("hi there"),
          editedAt: expect.any(BigInt),
        },
      },
      {
        tag: "ReactionPlaced",
        value: { messageId: "b1", participantId: PEER, emoji: "👍" },
      },
      { tag: "StatusChanged", value: { messageId: "b1", status: "Delivered" } },
    ]);
  });

  test("a link that is down leaves a message open and refuses an edit", async () => {
    // The host sends a message again under its id, which the worker keeps
    // once. An edit carries no id, so it is refused and the host undoes it
    // rather than send it again.
    const [alice, bob] = [new Device(), new Device()];
    const pair = linkedPair();
    await alice.start(pair.links[0]);
    await bob.start(pair.links[1]);
    pair.up.value = false;

    const message = await alice.act({
      tag: "NewMessage",
      value: {
        body: text("hi"),
        replyTo: undefined,
        messageId: "a1",
        timestamp: 5n,
      },
    });
    const edit = await alice.act({
      tag: "EditMessage",
      value: { messageId: "a0", body: text("hi there") },
    });
    pair.up.value = true;
    const again = await alice.act({
      tag: "NewMessage",
      value: {
        body: text("hi"),
        replyTo: undefined,
        messageId: "a1",
        timestamp: 5n,
      },
    });
    await pair.deliver();

    expect([message._unsafeUnwrapErr(), edit._unsafeUnwrapErr()]).toEqual([
      {
        tag: "HostFailure",
        value: { reason: "The other device is not reachable." },
      },
      {
        tag: "Domain",
        value: {
          tag: "V2",
          value: {
            tag: "Rejected",
            value: { reason: "The other device is not reachable." },
          },
        },
      },
    ]);
    expect(again.isOk()).toBe(true);
    expect(bob.feed.map((update) => update.tag)).toEqual(["New"]);
  });

  test("a message too long for the other device is refused for good", async () => {
    const [alice, bob] = [new Device(), new Device()];
    const pair = linkedPair();
    await alice.start(pair.links[0]);
    await bob.start(pair.links[1]);

    const refused = await alice.act({
      tag: "NewMessage",
      value: {
        body: text("é".repeat(PEER_TEXT_MAX_BYTES / 2 + 1)),
        replyTo: undefined,
        messageId: "a1",
        timestamp: 5n,
      },
    });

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
    expect(pair.pending()).toBe(0);
  });

  test("a message the host sends again reaches the other device once", async () => {
    const [alice, bob] = [new Device(), new Device()];
    const pair = linkedPair();
    await alice.start(pair.links[0]);
    await bob.start(pair.links[1]);
    const send = () =>
      alice.act({
        tag: "NewMessage",
        value: {
          body: text("hi"),
          replyTo: undefined,
          messageId: "a1",
          timestamp: 5n,
        },
      });

    expect((await send()).isOk()).toBe(true);
    expect((await send()).isOk()).toBe(true);
    await pair.deliver();

    expect(bob.feed.filter((update) => update.tag === "New")).toHaveLength(1);
  });

  test("a message sent again after a lost answer and a worker restart goes once", async () => {
    // The host did not get the first answer, the worker stopped, and the host
    // sends the message again under its id to the next worker. The other
    // device must not show it twice.
    const [alice, bob] = [new Device(), new Device()];
    const pair = linkedPair();
    await alice.start(pair.links[0]);
    await bob.start(pair.links[1]);
    const hi = {
      tag: "NewMessage" as const,
      value: {
        body: text("hi"),
        replyTo: undefined,
        messageId: "a1",
        timestamp: 5n,
      },
    };
    await alice.act(hi);

    await alice.start(pair.links[0]);
    const repeated = await alice.act(hi);
    const handed = pair.pending();
    await pair.deliver();

    expect([repeated.isOk(), handed]).toEqual([true, 1]);
    expect(bob.feed.filter((update) => update.tag === "New")).toHaveLength(1);
  });

  test("a message the other device holds already gets its receipt again", async () => {
    // A worker that could not keep the ids it sent hands a repeat on. The
    // other device keeps the message once and answers with its receipt
    // again, since the first receipt may be what got lost.
    const [alice, bob] = [new Device(), new Device()];
    const pair = linkedPair();
    alice.storageWorks = false;
    await alice.start(pair.links[0]);
    await bob.start(pair.links[1]);
    const hi = {
      tag: "NewMessage" as const,
      value: {
        body: text("hi"),
        replyTo: undefined,
        messageId: "a1",
        timestamp: 5n,
      },
    };
    await alice.act(hi);
    await pair.deliver();

    await alice.start(pair.links[0]);
    expect((await alice.act(hi)).isOk()).toBe(true);
    await pair.deliver();

    expect(bob.feed.filter((update) => update.tag === "New")).toHaveLength(1);
    expect(alice.feed).toEqual([
      { tag: "StatusChanged", value: { messageId: "a1", status: "Delivered" } },
      { tag: "StatusChanged", value: { messageId: "a1", status: "Delivered" } },
    ]);
  });

  test("an edit or a reaction the host sends again is handed on again", async () => {
    // Neither carries an id, so the worker cannot tell a repeat from a new
    // change; the host sends one again only when the product did not take it.
    const [alice, bob] = [new Device(), new Device()];
    const pair = linkedPair();
    await alice.start(pair.links[0]);
    await bob.start(pair.links[1]);
    const edit = {
      tag: "EditMessage" as const,
      value: { messageId: "a1", body: text("hi there") },
    };

    await alice.act(edit);
    await alice.act(edit);

    expect(pair.pending()).toBe(2);
  });

  test("the kept ids belong to one room and keep only the newest", () => {
    const encode = (value: unknown) =>
      bytesToHex(new TextEncoder().encode(JSON.stringify(value)));
    const many = Array.from({ length: SENT_IDS_KEPT + 2 }, (_, i) => `m${i}`);

    expect([
      parseSent(encode({ roomId: ROOM, sent: ["a1", 7, "a2"] }), ROOM),
      parseSent(encode({ roomId: "another-room", sent: ["a1"] }), ROOM),
      parseSent("not hex", ROOM),
      parseSent(undefined, ROOM),
      parseSent(encode({ roomId: ROOM, sent: many }), ROOM).length,
    ]).toEqual([["a1", "a2"], [], [], [], SENT_IDS_KEPT]);
  });

  test("a worker keeps the ids it handed on under its storage key", async () => {
    const alice = new Device();
    const pair = linkedPair();
    await alice.start(pair.links[0]);

    await alice.act({
      tag: "NewMessage",
      value: {
        body: text("hi"),
        replyTo: undefined,
        messageId: "a1",
        timestamp: 5n,
      },
    });

    expect(parseSent(alice.stored.get(SENT_STORAGE_KEY), ROOM)).toEqual(["a1"]);
  });

  test("an action the conversation takes no part in is not available, and another room is unknown", async () => {
    const alice = new Device();
    await alice.start(linkedPair().links[0]);

    const left = await alice.act({ tag: "Leave", value: undefined });
    const elsewhere = await alice.room!.answer({
      roomId: "another-room",
      action: { tag: "Seen", value: { messageId: "a1" } },
    });

    expect([left._unsafeUnwrapErr(), elsewhere._unsafeUnwrapErr()]).toEqual([
      { tag: "Domain", value: { tag: "V2", value: { tag: "NotAvailable" } } },
      { tag: "Domain", value: { tag: "V2", value: { tag: "UnknownRoom" } } },
    ]);
  });

  test("a host that sends no user actions leaves the room one-sided", async () => {
    const alice = new Device();
    alice.registers = false;

    expect(await alice.start(linkedPair().links[0])).toBe(false);
  });

  test("a relay frame of another shape is dropped", () => {
    expect(
      [
        "not json",
        "{}",
        '{"kind":"status","messageId":"a1","status":"Sent"}',
      ].map(parsePeerEvent),
    ).toEqual([undefined, undefined, undefined]);
  });
});
