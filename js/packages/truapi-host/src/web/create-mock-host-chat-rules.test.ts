// The mock serves the store through which the core decides feed updates, and
// decides room changes through the core's `chatRoomRule` export, so a product
// tested against it gets the answers a native host gives. Feed updates run
// through a real core: the client sends them, the core reads and writes the
// mock's store. The case ids name the acceptance cases each test covers.
import { afterEach, describe, expect, it } from "bun:test";

import { asProductId } from "@parity/truapi";
import type {
  ChatFeedUpdate,
  ChatMessage,
  ChatMessageBody,
  ChatRoomConfig,
  HostChatUpdateFeedError,
  TrUApiClient,
} from "@parity/truapi";

import {
  ChatFeedApplyCodec,
  ChatFeedApplyOutcomeCodec,
  ChatFeedReadCodec,
  ChatFeedSnapshotCodec,
  type ChatFeedRead,
} from "../chat-room-rules.js";
import type { ProductContext } from "../generated/host-callbacks.js";
import { createWasmRawCallbacks } from "../generated/host-callbacks-adapter.js";
import { createMockClient } from "../testing/create-mock-client.js";
import { wasmIsBuilt } from "../testing/require-wasm.js";
import {
  createMockHost,
  mockRuntimeConfig,
  type MockHost,
} from "./create-mock-host.js";

const PRODUCT: ProductContext = {
  productId: asProductId("p.dot"),
  executionKind: "App",
};
const STORED: ChatRoomConfig = { productSource: false, reactionDetails: false };

const text = (value: string): ChatMessageBody => ({
  tag: "Text",
  value: { text: value },
});

function message(
  messageId: string,
  fields: Partial<ChatMessage> = {},
): ChatMessage {
  return {
    messageId,
    origin: { participantId: "product" },
    timestamp: 1_700_000_000_000n,
    body: text("hi"),
    status: "Sent",
    reply: undefined,
    editedAt: undefined,
    reactions: [],
    request: false,
    ...fields,
  };
}

const clients = new Map<MockHost, TrUApiClient>();
const disposers: (() => void)[] = [];
afterEach(() => {
  for (const dispose of disposers.splice(0)) dispose();
  clients.clear();
});

/** A mock host behind a real core, with a room the product hosts. */
async function hostWithRoom(
  config: ChatRoomConfig = STORED,
  roomId = "main",
): Promise<MockHost> {
  const { client, host, dispose } = await createMockClient({
    executionKind: "Worker",
  });
  disposers.push(dispose);
  clients.set(host, client);
  await host.callbacks.chat!.createChatRoom(PRODUCT, roomId, {
    roomIdSource: roomId,
    name: roomId,
    config,
  });
  return host;
}

const refused = (error: HostChatUpdateFeedError) =>
  ({ tag: "Refused", value: { error } }) as const;
const applied = { tag: "Applied" } as const;

/** Send `update` from the product, and answer as the host answered it. */
async function feed(
  host: MockHost,
  update: ChatFeedUpdate,
  { roomId = "main" } = {},
) {
  const answer = await clients.get(host)!.chat.updateFeed({ roomId, update });
  if (answer.isOk()) return applied;
  const error = answer.error;
  if (error.tag !== "Domain")
    throw new Error(`updateFeed failed: ${error.tag}`);
  return refused(error.value.value as HostChatUpdateFeedError);
}

const suite = wasmIsBuilt("testing/truapi_server.js")
  ? describe
  : describe.skip;

suite("createMockHost with the core's chatRoomRule", () => {
  it("rejects a partial feed store even with updateChatFeed installed", async () => {
    const glue = await import(
      new URL("../../dist/wasm/testing/truapi_server.js", import.meta.url).href
    );
    await glue.default();
    const callbacks = createWasmRawCallbacks(createMockHost().callbacks);
    const { productId: _productId, ...config } = mockRuntimeConfig();
    for (const name of ["readChatFeed", "applyChatFeed"]) {
      const result = glue.WasmSigningHostRuntime.create(
        {
          ...callbacks,
          [name]: async () => new Uint8Array(),
          requestWorkerTransition: () => {},
        },
        config,
      );
      await expect(result).rejects.toBe(
        "supply readChatFeed and applyChatFeed together",
      );
    }
  });

  it("uses updateChatFeed when a direct host supplies neither storage callback", async () => {
    const { client, host, dispose } = await createMockClient({
      executionKind: "Worker",
      mock: { chatRoomRule: undefined },
    });
    disposers.push(dispose);
    clients.set(host, client);
    await host.callbacks.chat!.createChatRoom(PRODUCT, "main", {
      roomIdSource: "main",
      name: "main",
      config: STORED,
    });
    const update: ChatFeedUpdate = { tag: "New", value: message("m1") };
    expect(await feed(host, update)).toEqual(applied);
    expect(host.chatRoomDeclarations("main")?.feed).toEqual([
      { update, persist: true },
    ]);
    expect(host.chatRoomMessages("main")).toEqual([]);
  });

  it("has the core decide feed updates through its store, not updateChatFeed", async () => {
    const host = await hostWithRoom();

    await expect(
      host.callbacks.chat!.updateChatFeed!(
        PRODUCT,
        { roomId: "main", update: { tag: "New", value: message("m1") } },
        true,
      ),
    ).rejects.toThrow("the core decides feed updates through chatFeedStorage");
    expect(await feed(host, { tag: "New", value: message("m1") })).toEqual(
      applied,
    );
    expect(host.chatRoomMessages("main")!.map((held) => held.storedId)).toEqual(
      ["main/m1"],
    );
  });

  it("writes nothing and answers the room as it is when it no longer reads as the core read it", async () => {
    const host = await hostWithRoom();
    const storage = host.chatFeedStorage!;
    const product = new Uint8Array();
    const read: ChatFeedRead = { messageId: "m1", replyTo: undefined };
    const expected = ChatFeedSnapshotCodec.dec(
      await storage.readChatFeed(product, "main", ChatFeedReadCodec.enc(read)),
    );
    host.storeUserChatMessage(
      "main",
      message("m1", { origin: { participantId: "user" } }),
    );

    const answer = ChatFeedApplyOutcomeCodec.dec(
      await storage.applyChatFeed(
        product,
        "main",
        ChatFeedApplyCodec.enc({
          read,
          expected,
          write: {
            tag: "Insert",
            value: { storedId: "main/m1", replyTo: undefined },
          },
          update: { tag: "New", value: message("m1") },
        }),
      ),
    );

    expect(answer).toEqual({
      tag: "Changed",
      value: {
        current: {
          chatKey: "main",
          persist: true,
          target: {
            pushed: undefined,
            bare: { storedId: "m1", author: "User" },
          },
          replyTo: { pushed: undefined, bare: undefined },
        },
      },
    });
    expect(host.chatRoomMessages("main")!.map((held) => held.storedId)).toEqual(
      ["m1"],
    );
    expect(host.chatRoomDeclarations("main")?.feed ?? []).toEqual([]);
  });

  it("answers no room when the room is gone by the write, and the core reads that as an unknown room", async () => {
    const host = await hostWithRoom();
    const storage = host.chatFeedStorage!;
    const product = new Uint8Array();
    const read: ChatFeedRead = { messageId: "m1", replyTo: undefined };
    const expected = ChatFeedSnapshotCodec.dec(
      await storage.readChatFeed(product, "main", ChatFeedReadCodec.enc(read)),
    );
    await host.callbacks.chat!.deleteChatRoom!(PRODUCT, { roomId: "main" });

    const answer = ChatFeedApplyOutcomeCodec.dec(
      await storage.applyChatFeed(
        product,
        "main",
        ChatFeedApplyCodec.enc({
          read,
          expected,
          write: {
            tag: "Insert",
            value: { storedId: "main/m1", replyTo: undefined },
          },
          update: { tag: "New", value: message("m1") },
        }),
      ),
    );

    expect(expected?.chatKey).toBe("main");
    expect(answer).toEqual({ tag: "Changed", value: { current: undefined } });
    expect(
      ChatFeedSnapshotCodec.dec(
        await storage.readChatFeed(
          product,
          "main",
          ChatFeedReadCodec.enc(read),
        ),
      ),
    ).toBeUndefined();
    expect(await feed(host, { tag: "New", value: message("m1") })).toEqual(
      refused("UnknownRoom"),
    );
  });

  it("stores a new product message and refuses its id again (FEED-NEW-001, FEED-NEW-002, FEED-NEW-004)", async () => {
    const host = await hostWithRoom();

    expect(await feed(host, { tag: "New", value: message("m1") })).toEqual(
      applied,
    );
    expect(
      await feed(host, {
        tag: "New",
        value: message("m2", { origin: { participantId: "contact" } }),
      }),
    ).toEqual(applied);
    expect(
      await feed(host, {
        tag: "New",
        value: message("m1", { body: text("again") }),
      }),
    ).toEqual(refused("DuplicateMessage"));

    expect(host.chatRoomMessages("main")).toEqual([
      {
        storedId: "main/m1",
        author: "Product",
        message: message("m1"),
        replyTo: undefined,
        reactions: [],
      },
      {
        storedId: "main/m2",
        author: "Product",
        message: message("m2", { origin: { participantId: "contact" } }),
        replyTo: undefined,
        reactions: [],
      },
    ]);
  });

  it("keeps the ids of each room apart (FEED-NEW-003)", async () => {
    const host = await hostWithRoom();
    await host.callbacks.chat!.createChatRoom(PRODUCT, "other", {
      roomIdSource: "other",
      name: "other",
      config: STORED,
    });

    await feed(host, { tag: "New", value: message("m1") }, { roomId: "other" });

    expect(await feed(host, { tag: "New", value: message("m1") })).toEqual(
      applied,
    );
  });

  it("refuses an update to a room that is gone by the write (FEED-ROOM-003)", async () => {
    const host = await hostWithRoom();
    await host.callbacks.chat!.deleteChatRoom!(PRODUCT, { roomId: "main" });

    expect(
      await feed(host, { tag: "Deleted", value: { messageId: "m1" } }),
    ).toEqual(refused("UnknownRoom"));
  });

  it("refuses a change to a message the room does not hold (FEED-EDIT-003, FEED-DEL-003, FEED-REACT-001, FEED-STATUS-001, FEED-ORDER-001)", async () => {
    const host = await hostWithRoom();
    const updates: ChatFeedUpdate[] = [
      {
        tag: "Edited",
        value: { messageId: "nope", body: text("b"), editedAt: 1n },
      },
      { tag: "Deleted", value: { messageId: "nope" } },
      {
        tag: "ReactionPlaced",
        value: { messageId: "nope", participantId: "contact", emoji: "👍" },
      },
      { tag: "StatusChanged", value: { messageId: "nope", status: "Read" } },
      { tag: "Replaced", value: message("nope") },
    ];

    const answers = [];
    for (const update of updates) answers.push(await feed(host, update));

    expect(answers).toEqual(updates.map(() => refused("UnknownMessage")));
    expect(host.chatRoomMessages("main")).toEqual([]);
  });

  it("refuses to change a message of the user, and lets the contact react to it (FEED-EDIT-002, FEED-REPL-002, FEED-DEL-002, FEED-REACT-003, FEED-STATUS-003)", async () => {
    const host = await hostWithRoom();
    const sent = message("u1", {
      origin: { participantId: "user" },
      status: "Read",
    });
    host.storeUserChatMessage("main", sent);

    const changes: ChatFeedUpdate[] = [
      {
        tag: "Edited",
        value: { messageId: "u1", body: text("b"), editedAt: 1n },
      },
      { tag: "Replaced", value: message("u1") },
      { tag: "Deleted", value: { messageId: "u1" } },
    ];
    const answers = [];
    for (const update of changes) answers.push(await feed(host, update));
    answers.push(
      await feed(host, {
        tag: "ReactionPlaced",
        value: { messageId: "u1", participantId: "contact", emoji: "❤️" },
      }),
      await feed(host, {
        tag: "StatusChanged",
        value: { messageId: "u1", status: "Sent" },
      }),
    );

    expect(answers).toEqual([
      refused("NotOwner"),
      refused("NotOwner"),
      refused("NotOwner"),
      applied,
      applied,
    ]);
    expect(host.chatRoomMessages("main")).toEqual([
      {
        storedId: "u1",
        author: "User",
        message: { ...sent, status: "Sent" },
        reactions: [{ participantId: "contact", emoji: "❤️" }],
      },
    ]);
  });

  it("refuses an update that names the user in a room it stores (FEED-OWN-004)", async () => {
    const host = await hostWithRoom();
    await feed(host, { tag: "New", value: message("m1") });

    expect(
      await feed(host, {
        tag: "ReactionPlaced",
        value: { messageId: "m1", participantId: "user", emoji: "👍" },
      }),
    ).toEqual(refused("NotOwner"));
  });

  it("keeps one revision across edits, and a replace leaves the edit mark (FEED-EDIT-001, FEED-EDIT-004, FEED-REPL-001)", async () => {
    const host = await hostWithRoom();
    await feed(host, { tag: "New", value: message("m1", { body: text("a") }) });
    await feed(host, { tag: "New", value: message("c1") });

    for (const [body, editedAt] of [
      ["b", 1n],
      ["c", 2n],
    ] as const) {
      expect(
        await feed(host, {
          tag: "Edited",
          value: { messageId: "m1", body: text(body), editedAt },
        }),
      ).toEqual(applied);
    }
    expect(
      await feed(host, {
        tag: "Replaced",
        value: message("c1", { body: text("ended") }),
      }),
    ).toEqual(applied);

    const [edited, replaced] = host.chatRoomMessages("main")!;
    expect(edited).toEqual({
      storedId: "main/m1",
      author: "Product",
      message: message("m1", { body: text("c"), editedAt: 2n }),
      replyTo: undefined,
      previousBody: text("b"),
      reactions: [],
    });
    expect(replaced).toEqual({
      storedId: "main/c1",
      author: "Product",
      message: message("c1", { body: text("ended") }),
      replyTo: undefined,
      reactions: [],
    });
  });

  it("links a reply to a message the room holds and drops one it does not", async () => {
    const host = await hostWithRoom();
    await feed(host, { tag: "New", value: message("m1") });
    const replying = (messageId: string, quoted: string) =>
      message(messageId, {
        reply: { messageId: quoted, preview: undefined },
      });

    await feed(host, { tag: "New", value: replying("r1", "m1") });
    await feed(host, { tag: "New", value: replying("r2", "gone") });

    expect(
      host.chatRoomMessages("main")!.map(({ storedId, replyTo }) => ({
        storedId,
        replyTo,
      })),
    ).toEqual([
      { storedId: "main/m1", replyTo: undefined },
      { storedId: "main/r1", replyTo: "main/m1" },
      { storedId: "main/r2", replyTo: undefined },
    ]);
  });

  it("keeps one reaction per participant and emoji, and deletes a message with them (FEED-REACT-002, FEED-REACT-004, FEED-REACT-005, FEED-DEL-001)", async () => {
    const host = await hostWithRoom();
    await feed(host, { tag: "New", value: message("m1") });
    const react = (
      tag: "ReactionPlaced" | "ReactionRemoved",
      participantId: string,
    ) =>
      feed(host, {
        tag,
        value: { messageId: "m1", participantId, emoji: "👍" },
      });

    const answers = [
      await react("ReactionRemoved", "contact"),
      await react("ReactionPlaced", "contact"),
      await react("ReactionPlaced", "contact"),
      await react("ReactionPlaced", "product"),
    ];

    expect(answers).toEqual([applied, applied, applied, applied]);
    expect(host.chatRoomMessages("main")![0]!.reactions).toEqual([
      { participantId: "contact", emoji: "👍" },
      { participantId: "product", emoji: "👍" },
    ]);
    expect(
      await feed(host, { tag: "Deleted", value: { messageId: "m1" } }),
    ).toEqual(applied);
    expect(host.chatRoomMessages("main")).toEqual([]);
  });

  it("accepts a status change of a product message without a write (FEED-STATUS-002)", async () => {
    const host = await hostWithRoom();
    await feed(host, { tag: "New", value: message("m1") });

    expect(
      await feed(host, {
        tag: "StatusChanged",
        value: { messageId: "m1", status: "Read" },
      }),
    ).toEqual(applied);
    expect(host.chatRoomMessages("main")![0]!.message!.status).toBe("Sent");
    expect(host.chatRoomDeclarations("main")?.feed).toEqual([
      { update: { tag: "New", value: message("m1") }, persist: true },
      {
        update: {
          tag: "StatusChanged",
          value: { messageId: "m1", status: "Read" },
        },
        persist: true,
      },
    ]);
  });

  it("stores nothing for a room whose product keeps the messages (FEED-PERSIST-001)", async () => {
    const host = await hostWithRoom({
      productSource: true,
      reactionDetails: false,
    });

    expect(await feed(host, { tag: "New", value: message("p1") })).toEqual(
      applied,
    );
    expect(host.chatRoomMessages("main")).toEqual([]);
  });

  it("finds a message the product posted by the id it answers", async () => {
    const host = await hostWithRoom();
    const { messageId } = await host.callbacks.chat!.postChatMessage(PRODUCT, {
      roomId: "main",
      payload: { tag: "Text", value: { text: "hi" } },
      alt: undefined,
    });
    const deleted: ChatFeedUpdate = { tag: "Deleted", value: { messageId } };

    expect(await feed(host, { tag: "New", value: message(messageId) })).toEqual(
      refused("DuplicateMessage"),
    );
    expect(
      await feed(host, {
        tag: "Edited",
        value: { messageId, body: text("edited"), editedAt: 2n },
      }),
    ).toEqual(applied);
    expect(host.chatRoomMessages("main")).toEqual([
      {
        storedId: messageId,
        author: "Product",
        posted: { tag: "Text", value: { text: "hi" } },
        postedEdit: { body: text("edited"), editedAt: 2n },
        reactions: [],
      },
    ]);
    expect(await feed(host, deleted)).toEqual(applied);
    expect(await feed(host, deleted)).toEqual(refused("UnknownMessage"));
    expect(host.getChatMessageLog()).toHaveLength(1);
  });

  // A feed update finds a message by its scoped id, then by its bare id, so
  // a posted id must be free in both forms or it would name another message.
  it("answers a posted id that no message of the room holds, bare or scoped", async () => {
    const host = await hostWithRoom();
    host.storeUserChatMessage(
      "main",
      message("mock-message:0", { origin: { participantId: "user" } }),
    );
    await feed(host, { tag: "New", value: message("mock-message:1") });

    const { messageId } = await host.callbacks.chat!.postChatMessage(PRODUCT, {
      roomId: "main",
      payload: { tag: "Text", value: { text: "hi" } },
      alt: undefined,
    });

    expect(messageId).toBe("mock-message:2");
    expect(
      host
        .chatRoomMessages("main")
        ?.map(({ storedId, author }) => [storedId, author]),
    ).toEqual([
      ["mock-message:0", "User"],
      ["main/mock-message:1", "Product"],
      ["mock-message:2", "Product"],
    ]);
  });

  // FEED-REPL: the edit mark of the message stays as it is.
  it("keeps the edit mark of a posted message it replaces", async () => {
    const host = await hostWithRoom();
    const post = async () =>
      (
        await host.callbacks.chat!.postChatMessage(PRODUCT, {
          roomId: "main",
          payload: { tag: "Text", value: { text: "hi" } },
          alt: undefined,
        })
      ).messageId;
    const edited = await post();
    const unedited = await post();
    await feed(host, {
      tag: "Edited",
      value: { messageId: edited, body: text("edited"), editedAt: 2n },
    });

    for (const messageId of [edited, unedited]) {
      expect(
        await feed(host, {
          tag: "Replaced",
          value: message(messageId, { body: text("replaced"), editedAt: 9n }),
        }),
      ).toEqual(applied);
    }

    expect(
      host
        .chatRoomMessages("main")
        ?.map((stored) => [
          stored.storedId,
          stored.message?.body,
          stored.message?.editedAt,
        ]),
    ).toEqual([
      [edited, text("replaced"), 2n],
      [unedited, text("replaced"), undefined],
    ]);
  });

  it("records only the updates it applied", async () => {
    const host = await hostWithRoom();
    await feed(host, { tag: "New", value: message("m1") });

    expect(await feed(host, { tag: "New", value: message("m1") })).toEqual(
      refused("DuplicateMessage"),
    );
    expect(host.chatRoomDeclarations("main")?.feed).toHaveLength(1);
  });

  it("stores one of two racing updates with the same id, and writes nothing for the other", async () => {
    // The core dispatches the three updates at once. Each reads, decides and
    // asks for a write that the store makes only if the room still reads as
    // it did, so one `New` is stored and the other is refused from the room
    // as it is at its write. The edit applies or finds no message, as it is
    // ordered before or after the `New` that was stored.
    const host = await hostWithRoom();

    const [first, second, edited] = await Promise.all([
      feed(host, { tag: "New", value: message("m1") }),
      feed(host, { tag: "New", value: message("m1") }),
      feed(host, {
        tag: "Edited",
        value: { messageId: "m1", body: text("b"), editedAt: 1n },
      }),
    ]);

    expect([first, second].sort((a, b) => a.tag.localeCompare(b.tag))).toEqual([
      applied,
      refused("DuplicateMessage"),
    ]);
    expect([applied, refused("UnknownMessage")]).toContainEqual(edited);
    expect(host.chatRoomMessages("main")!.map((held) => held.storedId)).toEqual(
      ["main/m1"],
    );
    expect(host.chatRoomDeclarations("main")?.feed).toHaveLength(
      edited.tag === "Applied" ? 2 : 1,
    );
  });

  it("discards messages and preview only when productSource changes (ROOM-CFG-001, ROOM-CFG-002, ROOM-CFG-003)", async () => {
    const host = await hostWithRoom();
    const chat = host.callbacks.chat!;
    const create = (config: ChatRoomConfig) =>
      chat.createChatRoom(PRODUCT, "main", {
        roomIdSource: "main",
        name: "main",
        config,
      });
    const preview = {
      timestamp: undefined,
      badge: undefined,
      lastMessage: undefined,
      lastReaction: undefined,
      unseenReactions: 0,
      pinned: true,
      activity: undefined,
    };
    await feed(host, { tag: "New", value: message("m1") });
    await chat.setChatRoomPreview!(PRODUCT, { roomId: "main", preview });

    await create(STORED);
    await create({ productSource: false, reactionDetails: true });
    const kept = {
      messages: host.chatRoomMessages("main")!.map((held) => held.storedId),
      preview: host.chatRoomDeclarations("main")?.preview,
    };
    await create({ productSource: true, reactionDetails: true });

    expect(kept).toEqual({ messages: ["main/m1"], preview });
    expect(host.chatRoomMessages("main")).toEqual([]);
    expect(host.chatRoomDeclarations("main")?.preview).toBeUndefined();
  });

  it("deletes only a room the product hosts, with what it holds (ROOM-DEL-001, ROOM-DEL-003)", async () => {
    const host = await hostWithRoom();
    await feed(host, { tag: "New", value: message("m1") });

    expect(
      await host.callbacks.chat!.deleteChatRoom!(PRODUCT, {
        roomId: "never",
      }),
    ).toBe("Applied");
    expect(host.chatRoomMessages("main")).toHaveLength(1);

    expect(
      await host.callbacks.chat!.deleteChatRoom!(PRODUCT, { roomId: "main" }),
    ).toBe("Applied");
    expect(host.chatRoomMessages("main")).toBeUndefined();
    expect(host.chatRoomDeclarations("main")).toBeUndefined();
    expect(host.getChatRooms()).toEqual([]);
  });
});

describe("createMockHost without chatRoomRule", () => {
  it("keeps feed updates on updateChatFeed and serves no feed store", () => {
    expect(createMockHost().chatFeedStorage).toBeUndefined();
  });

  it("stores a message of the user, but no feed update", async () => {
    const host = createMockHost();
    await host.callbacks.chat!.createChatRoom(PRODUCT, "main", {
      roomIdSource: "main",
      name: "main",
      config: STORED,
    });
    const sent = message("u1", { origin: { participantId: "user" } });
    host.storeUserChatMessage("main", sent);

    expect(
      await host.callbacks.chat!.updateChatFeed!(
        PRODUCT,
        { roomId: "main", update: { tag: "New", value: message("m1") } },
        true,
      ),
    ).toEqual(applied);
    expect(host.chatRoomMessages("main")).toEqual([
      { storedId: "u1", author: "User", message: sent, reactions: [] },
    ]);
    expect(() => host.storeUserChatMessage("main", sent)).toThrow(
      "chat room main holds u1",
    );
    expect(() => host.storeUserChatMessage("other", sent)).toThrow(
      "the product hosts no chat room other",
    );
  });
});
