import { describe, expect, test } from "bun:test";
import { errAsync, okAsync } from "neverthrow";
import type {
  ChatFeedUpdate,
  ProductChatUserActionRequest,
} from "@parity/truapi";
import { parsePeerEvent } from "../../worker/relay-peer-link";
import {
  PEER,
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

  chat(): UserActionsChat {
    const chat = {
      createRoom: () => okAsync({ status: "New" as const, roomId: ROOM }),
      registerUserActions: () =>
        this.registers
          ? okAsync<undefined, never>(undefined)
          : errAsync({ tag: "Unsupported" as const }),
      onUserAction: () => ({ unsubscribe() {} }),
      updateFeed: (request: { update: ChatFeedUpdate }) => {
        this.feed.push(request.update);
        return okAsync<undefined, never>(undefined);
      },
    };
    return chat as unknown as UserActionsChat;
  }

  async start(peer: PeerLink): Promise<boolean> {
    this.room = new UserActionsRoom({ chat: this.chat(), peer });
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

  test("a message the link cannot take is refused, and nothing is made up", async () => {
    const [alice, bob] = [new Device(), new Device()];
    const pair = linkedPair();
    await alice.start(pair.links[0]);
    await bob.start(pair.links[1]);
    pair.up.value = false;

    const refused = await alice.act({
      tag: "NewMessage",
      value: {
        body: text("hi"),
        replyTo: undefined,
        messageId: "a1",
        timestamp: 5n,
      },
    });
    await pair.deliver();

    expect(refused._unsafeUnwrapErr()).toEqual({
      tag: "Domain",
      value: {
        tag: "V2",
        value: {
          tag: "Rejected",
          value: { reason: "The other device is not reachable." },
        },
      },
    });
    expect([alice.feed, bob.feed]).toEqual([[], []]);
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
