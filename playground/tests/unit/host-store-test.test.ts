import { describe, expect, test } from "bun:test";
import { errAsync, okAsync } from "neverthrow";
import type {
  ChatFeedUpdate,
  HostChatCreateRoomRequest,
  HostChatListSubscribeItem,
  Observer,
} from "@parity/truapi";
import { bytesToHex } from "@parity/truapi/scale";
import {
  HOST_STORE_BADGE_ROOM,
  HOST_STORE_COMMAND,
  HOST_STORE_COMPARE_ROOM,
  HOST_STORE_FOOTER_TEXT,
  HOST_STORE_FOOTER_TYPE,
  HOST_STORE_MESSAGE_ID,
  HOST_STORE_PLACEHOLDER,
  HOST_STORE_STORAGE_KEY,
  HOST_STORE_TEST_ROOM,
  HostStoreTest,
  type HostStoreChat,
  type HostStoreStorage,
} from "../../worker/host-store-test";

const OBSERVABLE_INTEROP: symbol | string =
  (typeof Symbol === "function" &&
    (Symbol as { observable?: symbol }).observable) ||
  "@@observable";

type Call = { method: string; request: unknown };

/**
 * A host that keeps rooms across worker processes, like the native store
 * does across an app restart. Each `HostStoreTest` is one worker process.
 */
class FakeHost {
  readonly calls: Call[] = [];
  readonly rooms = new Set<string>();
  readonly messages = new Map<string, Map<string, string>>();
  refuse: string | undefined;

  chat(): HostStoreChat {
    const record = (method: string, request: unknown) => {
      this.calls.push({ method, request });
      return this.refuse === method;
    };
    const accepted = () => okAsync<undefined, never>(undefined);
    const chat = {
      createRoom: (request: HostChatCreateRoomRequest) => {
        if (record("createRoom", request)) {
          return errAsync({ tag: "Domain", value: "UnsupportedConfig" });
        }
        const roomId = `room-of-${request.roomIdSource}`;
        const status = this.rooms.has(roomId) ? "Exists" : "New";
        this.rooms.add(roomId);
        return okAsync({ status, roomId });
      },
      setRoomMetadata: (request: unknown) =>
        record("setRoomMetadata", request)
          ? errAsync({ tag: "Domain", value: "UnknownRoom" })
          : accepted(),
      setRoomPreview: (request: unknown) =>
        record("setRoomPreview", request)
          ? errAsync({ tag: "Domain", value: "UnknownRoom" })
          : accepted(),
      setRoomFooter: (request: unknown) =>
        record("setRoomFooter", request)
          ? errAsync({ tag: "Domain", value: "UnknownRoom" })
          : accepted(),
      updateFeed: (request: { roomId: string; update: ChatFeedUpdate }) => {
        if (record("updateFeed", request)) {
          return errAsync({ tag: "Domain", value: "NotOwner" });
        }
        const feed = this.messages.get(request.roomId) ?? new Map();
        this.messages.set(request.roomId, feed);
        const { update } = request;
        if (update.tag === "New") {
          if (feed.has(update.value.messageId)) {
            return errAsync({ tag: "Domain", value: "DuplicateMessage" });
          }
          feed.set(update.value.messageId, "Hello");
        } else if (update.tag === "Deleted") {
          feed.delete(update.value.messageId);
        } else if (update.tag === "Edited" || update.tag === "ReactionPlaced") {
          if (!feed.has(update.value.messageId)) {
            return errAsync({ tag: "Domain", value: "UnknownMessage" });
          }
        }
        return accepted();
      },
      deleteRoom: (request: { roomId: string }) => {
        if (record("deleteRoom", request)) {
          return errAsync({ tag: "Domain", value: "NotRoomHost" });
        }
        this.rooms.delete(request.roomId);
        this.messages.delete(request.roomId);
        return accepted();
      },
      listSubscribe: () => {
        const observable = {
          subscribe: (
            observer: Partial<Observer<HostChatListSubscribeItem>> = {},
          ) => {
            observer.next?.({
              rooms: [...this.rooms].map((roomId) => ({
                roomId,
                participatingAs: "RoomHost" as const,
              })),
            });
            return { unsubscribe() {}, subscriptionId: "fake" };
          },
          [OBSERVABLE_INTEROP as typeof Symbol.observable]() {
            return observable;
          },
        };
        return observable;
      },
    };
    return chat as unknown as HostStoreChat;
  }

  /** Product-scoped storage that, like the host's, outlives a worker. */
  readonly stored = new Map<string, string>();

  storage(): HostStoreStorage {
    const storage = {
      read: ({ key }: { key: string }) =>
        okAsync({ value: this.stored.get(key) }),
      write: ({ key, value }: { key: string; value: string }) => {
        this.stored.set(key, value);
        return okAsync<undefined, never>(undefined);
      },
      clear: ({ key }: { key: string }) => {
        this.stored.delete(key);
        return okAsync<undefined, never>(undefined);
      },
    };
    return storage as unknown as HostStoreStorage;
  }

  methods(): string[] {
    return this.calls.map(({ method }) => method);
  }

  /** Chat calls made since `from`: every room write, and room creation. */
  methodsSince(from: number): string[] {
    return this.calls.slice(from).map(({ method }) => method);
  }
}

const TEST_ROOM_ID = `room-of-${HOST_STORE_TEST_ROOM.source}`;
const COMPARE_ROOM_ID = `room-of-${HOST_STORE_COMPARE_ROOM.source}`;
const BADGE_ROOM_ID = `room-of-${HOST_STORE_BADGE_ROOM.source}`;

/** Every badge any call wrote, to show the host count is never overridden. */
function writtenBadges(host: FakeHost): unknown[] {
  return host.calls
    .filter(({ method }) => method === "setRoomPreview")
    .map(({ request }) => (request as { preview: { badge?: unknown } }).preview)
    .filter((preview) => "badge" in preview)
    .map((preview) => preview.badge);
}

function worker(host: FakeHost): HostStoreTest {
  return new HostStoreTest({
    chat: host.chat(),
    storage: host.storage(),
    revision: "test-revision",
    now: () => 1_000_000_000,
    roomListTimeoutMs: 50,
  });
}

function send(test: HostStoreTest, command: string): Promise<string> {
  return test.handle(`${HOST_STORE_COMMAND} ${command}`.trim());
}

async function setUp(host: FakeHost): Promise<HostStoreTest> {
  const test = worker(host);
  await send(test, "setup");
  await send(test, "confirm setup");
  return test;
}

describe("HostStoreTest", () => {
  test("recognises only its own command", () => {
    expect(HostStoreTest.isCommand(HOST_STORE_COMMAND)).toBe(true);
    expect(HostStoreTest.isCommand(`${HOST_STORE_COMMAND} setup`)).toBe(true);
    expect(HostStoreTest.isCommand(`${HOST_STORE_COMMAND}s`)).toBe(false);
    expect(HostStoreTest.isCommand("!diagnose")).toBe(false);
  });

  test("help and status make no host call", async () => {
    const host = new FakeHost();
    const test = worker(host);
    await send(test, "");
    await send(test, "status");
    expect(host.calls).toEqual([]);
  });

  test("setup pins the older test room above the newer comparison room and docks the footer card", async () => {
    const host = new FakeHost();
    const reply = await send(worker(host), "setup");

    expect(reply).toContain("✅ setup · host accepted");
    expect(reply).toContain(`confirm setup`);
    expect(host.calls).toEqual([
      {
        method: "createRoom",
        request: {
          roomIdSource: HOST_STORE_TEST_ROOM.source,
          name: HOST_STORE_TEST_ROOM.name,
          config: { productSource: false, reactionDetails: false },
        },
      },
      {
        method: "createRoom",
        request: {
          roomIdSource: HOST_STORE_COMPARE_ROOM.source,
          name: HOST_STORE_COMPARE_ROOM.name,
          config: { productSource: false, reactionDetails: false },
        },
      },
      {
        method: "setRoomMetadata",
        request: {
          roomId: TEST_ROOM_ID,
          metadata: {
            name: HOST_STORE_TEST_ROOM.name,
            description: "Disposable TrUAPI Playground room",
            icon: { tag: "Keep" },
            placeholder: HOST_STORE_PLACEHOLDER,
          },
        },
      },
      {
        method: "setRoomPreview",
        request: {
          roomId: COMPARE_ROOM_ID,
          preview: {
            timestamp: BigInt(1_000_000_000),
            unseenReactions: 0,
            pinned: false,
          },
        },
      },
      {
        method: "setRoomPreview",
        request: {
          roomId: TEST_ROOM_ID,
          preview: {
            timestamp: BigInt(1_000_000_000 - 3_600_000),
            unseenReactions: 0,
            pinned: true,
          },
        },
      },
      {
        method: "setRoomFooter",
        request: {
          roomId: TEST_ROOM_ID,
          footer: {
            tag: "Card",
            value: { messageType: HOST_STORE_FOOTER_TYPE, payload: "0x01" },
          },
        },
      },
    ]);
  });

  test("an accepted step stays pending until the tester confirms what they saw", async () => {
    const host = new FakeHost();
    const test = worker(host);
    await send(test, "setup");

    expect(test.status()).toContain("| setup | ✅ | ⏳ |");
    expect(test.status()).toContain("**Seen: 1 ⏳ · API: 1 ✅**");

    const blocked = await send(test, "new");
    expect(blocked).toContain("First record setup.");
    expect(host.methods()).not.toContain("updateFeed");

    await send(test, "reject setup the pin is missing");
    expect(test.status()).toContain("| setup | ✅ | ❌ | the pin is missing |");
  });

  test("setup in a new worker process, during the restart check, makes no room call", async () => {
    const host = new FakeHost();
    await setUp(host);
    const callsBefore = host.calls.length;
    const restarted = worker(host);

    const reply = await send(restarted, "setup");

    expect(reply).toContain("⏭ setup not run");
    expect(host.methodsSince(callsBefore)).toEqual([]);
    expect(restarted.status()).toContain("| restart | – | ⏳ |");
  });

  test("a step that is still running refuses a duplicate", async () => {
    const host = new FakeHost();
    const test = worker(host);
    const first = send(test, "setup");
    const second = await send(test, "setup");
    expect(second).toContain(`⏳ setup is still running`);
    expect(await first).toContain("✅ setup · host accepted");
  });

  test("a new worker process checks the restart before it writes, and never replays setup", async () => {
    const host = new FakeHost();
    await setUp(host);
    const callsBefore = host.calls.length;

    // The app restarted: a new worker process with no memory of the run.
    const restarted = worker(host);
    expect(restarted.status()).toContain("| restart | – | ⏳ |");
    const blocked = await send(restarted, "new");
    expect(blocked).toContain("check the restart first");

    // The host still asks for the footer it kept; the card needs no write.
    const footer = JSON.stringify(restarted.renderFooter(TEST_ROOM_ID));
    expect(footer).toContain(HOST_STORE_FOOTER_TEXT);
    expect(host.calls.length).toBe(callsBefore);

    await send(restarted, "confirm restart");
    const reply = await send(restarted, "new");

    expect(reply).toContain("✅ new · host accepted");
    // The room id comes from product storage and the read-only room list: no
    // room is created, and no metadata, preview or footer write follows.
    expect(host.methodsSince(callsBefore)).toEqual(["updateFeed"]);
  });

  test("the feed steps change one message under one stable id", async () => {
    const host = new FakeHost();
    const test = await setUp(host);
    for (const step of ["new", "edit", "react", "delete"]) {
      expect(await send(test, step)).toContain(`✅ ${step} · host accepted`);
      await send(test, `confirm ${step}`);
      if (step === "new") await send(test, "confirm read");
    }
    const updates = host.calls
      .filter(({ method }) => method === "updateFeed")
      .map(({ request }) => (request as { update: ChatFeedUpdate }).update);

    expect(updates.map((update) => update.tag)).toEqual([
      "New",
      "Edited",
      "ReactionPlaced",
      "Deleted",
    ]);
    expect(new Set(updates.map((update) => update.value.messageId))).toEqual(
      new Set([HOST_STORE_MESSAGE_ID]),
    );
    expect(updates[2]).toEqual({
      tag: "ReactionPlaced",
      value: {
        messageId: HOST_STORE_MESSAGE_ID,
        participantId: "product",
        emoji: "👍",
      },
    });
  });

  test("a host refusal fails only its own step and blocks its observation", async () => {
    const host = new FakeHost();
    const test = await setUp(host);
    host.refuse = "updateFeed";

    const reply = await send(test, "new");

    expect(reply).toContain("❌ new failed: update_feed New refused:");
    expect(reply).toContain("NotOwner");
    expect(test.status()).toContain("| setup | ✅ | ✅ |");
    expect(test.status()).toContain(
      "| new | ❌ | ⛔ | API step failed; update_feed New refused:",
    );
    expect(await send(test, "confirm new")).toContain("not waiting");
  });

  test("a missing test room fails the step without creating it", async () => {
    const host = new FakeHost();
    await setUp(host);
    host.rooms.delete(TEST_ROOM_ID);
    const restarted = worker(host);
    await send(restarted, "confirm restart");
    const callsBefore = host.calls.length;

    const reply = await send(restarted, "new");

    expect(reply).toContain("❌ new failed");
    expect(reply).toContain("no longer lists");
    expect(host.methodsSince(callsBefore)).toEqual([]);
    expect(host.rooms.has(TEST_ROOM_ID)).toBe(false);
  });

  test("lost room ids fail every room step closed, with no room call at all", async () => {
    const host = new FakeHost();
    await setUp(host);
    host.stored.clear();
    const restarted = worker(host);
    await send(restarted, "confirm restart");
    const callsBefore = host.calls.length;

    const feed = await send(restarted, "new");
    const deleted = await send(restarted, "delete-room");
    const cleanup = await send(restarted, "cleanup");

    expect(feed).toContain("❌ new failed: no recorded id for");
    expect(deleted).toContain("❌ delete-room failed: no recorded id for");
    expect(cleanup).toContain("Host Store Test: id not recorded, not deleted");
    expect(cleanup).toContain(
      "Host Store Compare: id not recorded, not deleted",
    );
    expect(cleanup).toContain(`Recover: ${HOST_STORE_COMMAND} setup`);
    expect(host.methodsSince(callsBefore)).toEqual([]);
  });

  test("setup recovers the id of an existing test room, and cleanup then deletes only that", async () => {
    const host = new FakeHost();
    await setUp(host);
    host.stored.clear();
    const restarted = worker(host);
    const callsBefore = host.calls.length;

    const recovered = await send(restarted, "setup");
    const cleanup = await send(restarted, "cleanup");

    expect(recovered).toContain("only its id was recorded");
    expect(cleanup).toContain("Host Store Test: deleted");
    expect(cleanup).toContain(
      "Host Store Compare: id not recorded, not deleted",
    );
    expect(host.calls.slice(callsBefore)).toEqual([
      {
        method: "createRoom",
        request: {
          roomIdSource: HOST_STORE_TEST_ROOM.source,
          name: HOST_STORE_TEST_ROOM.name,
          config: { productSource: false, reactionDetails: false },
        },
      },
      { method: "deleteRoom", request: { roomId: TEST_ROOM_ID } },
    ]);
  });

  test("cleanup after a restart deletes the recorded rooms and creates none", async () => {
    const host = new FakeHost();
    await setUp(host);
    host.rooms.delete(COMPARE_ROOM_ID);
    const restarted = worker(host);
    const callsBefore = host.calls.length;

    const reply = await send(restarted, "cleanup");

    expect(reply).toContain(
      "Host Store Test: deleted; Host Store Compare: already gone",
    );
    expect(host.calls.slice(callsBefore)).toEqual([
      { method: "deleteRoom", request: { roomId: TEST_ROOM_ID } },
    ]);
    expect(host.stored.size).toBe(0);
  });

  test("a malformed id record is treated as no record", async () => {
    const host = new FakeHost();
    host.rooms.add("room-of-another-product-room");
    host.stored.set(
      HOST_STORE_STORAGE_KEY,
      bytesToHex(
        new TextEncoder().encode(JSON.stringify({ test: 42, compare: "" })),
      ),
    );
    const test = worker(host);
    await send(test, "skip restart");

    const reply = await send(test, "cleanup");

    expect(reply).toContain("Host Store Test: id not recorded, not deleted");
    expect(host.calls).toEqual([]);
  });

  test("recreate makes the same room id with no footer, metadata or preview write", async () => {
    const host = new FakeHost();
    const test = await setUp(host);
    expect(await send(test, "delete-room")).toContain(
      "✅ delete-room · host accepted",
    );
    await send(test, "confirm delete-room");
    const callsBefore = host.calls.length;

    const reply = await send(test, "recreate");

    expect(reply).toContain("same room id, nothing else written");
    expect(host.calls.slice(callsBefore)).toEqual([
      {
        method: "createRoom",
        request: {
          roomIdSource: HOST_STORE_TEST_ROOM.source,
          name: HOST_STORE_TEST_ROOM.name,
          config: { productSource: false, reactionDetails: false },
        },
      },
    ]);
  });

  test("a footer the host kept after recreate is still drawn and reported", async () => {
    const host = new FakeHost();
    const test = await setUp(host);
    await send(test, "delete-room");
    await send(test, "confirm delete-room");
    await send(test, "recreate");

    // A host that kept the deleted room's footer asks for it again. Drawing
    // it keeps the contamination visible to the tester.
    expect(JSON.stringify(test.renderFooter(TEST_ROOM_ID))).toContain(
      HOST_STORE_FOOTER_TEXT,
    );
    const reply = await send(test, "confirm recreate");

    expect(reply).toContain("so it kept the old footer");
    expect(test.status()).toContain(
      `| recreate | ✅ | ✅ | host drew "${HOST_STORE_FOOTER_TEXT}" for the new room ×1 |`,
    );
  });

  test("recreate fails when the deleted room still exists", async () => {
    const host = new FakeHost();
    const test = await setUp(host);

    const reply = await send(test, "recreate");

    expect(reply).toContain("❌ recreate failed");
    expect(reply).toContain("returned Exists");
  });

  test("delete-room fails when the host still lists the room", async () => {
    const host = new FakeHost();
    await setUp(host);
    const chat = host.chat();
    // A host that accepts the delete but keeps the room.
    const keeping = new HostStoreTest({
      chat: { ...chat, deleteRoom: () => okAsync<undefined, never>(undefined) },
      storage: host.storage(),
      revision: "test-revision",
      roomListTimeoutMs: 20,
    });
    await send(keeping, "skip restart");

    const reply = await send(keeping, "delete-room");

    expect(reply).toContain("❌ delete-room failed");
    expect(reply).toContain("still lists the room");
  });

  test("cleanup deletes only the two test rooms", async () => {
    const host = new FakeHost();
    host.rooms.add("room-of-someone-elses-room");
    const test = await setUp(host);
    await send(test, "new");
    const callsBefore = host.calls.length;

    // Cleanup runs even while an observation is pending.
    const reply = await send(test, "cleanup");

    expect(reply).toContain("✅ cleanup · host accepted");
    expect(host.calls.slice(callsBefore)).toEqual([
      { method: "deleteRoom", request: { roomId: TEST_ROOM_ID } },
      { method: "deleteRoom", request: { roomId: COMPARE_ROOM_ID } },
    ]);
    expect([...host.rooms]).toEqual(["room-of-someone-elses-room"]);
  });

  test("a new worker process reports only what happened in it", () => {
    const fresh = worker(new FakeHost());
    expect(fresh.status()).toEqual(
      [
        "## Host Store Test",
        "",
        "Worker test-revision · this process since 13:46 UTC",
        "",
        "**Seen: 1 ⏳ · API: none**",
        "",
        "| Step | API | Seen | Note |",
        "| --- | --- | --- | --- |",
        "| restart | – | ⏳ |  |",
        "",
        "API ✅ = the host accepted the call. Seen = only what you confirmed or rejected.",
      ].join("\n"),
    );
  });

  // The decisions of the Pixel run after its restart: the report keeps the
  // rejected recreate and the worker's own footer evidence apart from passes.
  test("the report lists each step with its API result and what was seen", async () => {
    const host = new FakeHost();
    await setUp(host);
    const restarted = worker(host);
    await send(restarted, "confirm restart");
    for (const step of ["new", "edit", "react", "delete", "delete-room"]) {
      await send(restarted, step);
      await send(restarted, `confirm ${step}`);
      if (step === "new") await send(restarted, "confirm read");
    }
    await send(restarted, "recreate");
    restarted.renderFooter(TEST_ROOM_ID);
    await send(
      restarted,
      "reject recreate expected text field, saw Test footer",
    );

    expect(restarted.status()).toEqual(
      [
        "## Host Store Test",
        "",
        "Worker test-revision · this process since 13:46 UTC",
        "",
        "**Seen: 7 ✅ · 1 ❌ · API: 6 ✅**",
        "",
        "| Step | API | Seen | Note |",
        "| --- | --- | --- | --- |",
        "| restart | – | ✅ |  |",
        "| new | ✅ | ✅ |  |",
        "| read | – | ✅ |  |",
        "| edit | ✅ | ✅ |  |",
        "| react | ✅ | ✅ |  |",
        "| delete | ✅ | ✅ |  |",
        "| delete-room | ✅ | ✅ |  |",
        `| recreate | ✅ | ❌ | expected text field, saw Test footer; host drew "${HOST_STORE_FOOTER_TEXT}" for the new room ×1 |`,
        "",
        "API ✅ = the host accepted the call. Seen = only what you confirmed or rejected.",
      ].join("\n"),
    );
  });

  test("the default run never writes a badge, so the host shows its own count", async () => {
    const host = new FakeHost();
    const test = await setUp(host);
    for (const step of ["new", "edit", "react", "delete", "delete-room"]) {
      await send(test, step);
      await send(test, `confirm ${step}`);
      if (step === "new") await send(test, "confirm read");
    }
    await send(test, "recreate");

    expect(writtenBadges(host)).toEqual([]);
  });

  test("new asks for the list before the room is opened, then read is its own check with no write", async () => {
    const host = new FakeHost();
    const test = await setUp(host);
    const callsBefore = host.calls.length;

    const posted = await send(test, "new");
    expect(posted).toContain("Do not open Host Store Test");
    expect(posted).toContain("unread badge 1");
    expect(host.methodsSince(callsBefore)).toEqual(["updateFeed"]);

    // The room is read only after the list was checked.
    const readPrompt = await send(test, "confirm new");
    expect(readPrompt).toContain("open Host Store Test");
    expect(readPrompt).toContain("no badge on Host Store Test");
    expect(await send(test, "edit")).toContain("First record read.");

    const callsBeforeRead = host.calls.length;
    await send(test, "confirm read");
    expect(host.calls.length).toBe(callsBeforeRead);
    expect(test.status()).toContain("| new | ✅ | ✅ |");
    expect(test.status()).toContain("| read | – | ✅ |");
  });

  test("a list checked too late is rejected on new and read is still asked", async () => {
    const host = new FakeHost();
    const test = await setUp(host);
    await send(test, "new");

    const reply = await send(test, "reject new opened the room first");

    expect(reply).toContain("❌ new rejected: opened the room first");
    expect(reply).toContain("Then: !test-host-store confirm read");
    expect(test.status()).toContain(
      "| new | ✅ | ❌ | opened the room first |",
    );
  });

  test("the product badge check writes only its own room, before or after the restart check", async () => {
    const host = new FakeHost();
    await setUp(host);
    const restarted = worker(host);
    const callsBefore = host.calls.length;

    const reply = await send(restarted, "badge");

    expect(reply).toContain("✅ badge · host accepted");
    expect(reply).toContain("product badge 3");
    expect(host.calls.slice(callsBefore)).toEqual([
      {
        method: "createRoom",
        request: {
          roomIdSource: HOST_STORE_BADGE_ROOM.source,
          name: HOST_STORE_BADGE_ROOM.name,
          config: { productSource: false, reactionDetails: false },
        },
      },
      {
        method: "setRoomPreview",
        request: {
          roomId: BADGE_ROOM_ID,
          preview: {
            badge: { tag: "UnreadCount", value: { count: 3 } },
            unseenReactions: 0,
            pinned: false,
          },
        },
      },
    ]);
    // The restart check of the test room is still waiting.
    expect(restarted.status()).toContain("| restart | – | ⏳ |");
    await send(restarted, "confirm badge");
    expect(await send(restarted, "new")).toContain("check the restart first");
  });

  test("cleanup removes the product badge room with the others, and a later process still finds it", async () => {
    const host = new FakeHost();
    const test = await setUp(host);
    await send(test, "skip restart");
    await send(test, "badge");
    const restarted = worker(host);
    const callsBefore = host.calls.length;

    const reply = await send(restarted, "cleanup");

    expect(reply).toContain("Product Badge Test: deleted");
    expect(host.methodsSince(callsBefore)).toEqual([
      "deleteRoom",
      "deleteRoom",
      "deleteRoom",
    ]);
    expect(host.rooms.size).toBe(0);
    expect(host.stored.size).toBe(0);
  });

  test("an unknown checkpoint or command changes nothing", async () => {
    const host = new FakeHost();
    const test = worker(host);
    expect(await send(test, "confirm everything")).toContain("Unknown check");
    expect(await send(test, "skip setup")).toContain(
      "Only restart can be skipped",
    );
    expect(await send(test, "delete-all-rooms")).toContain("Unknown command");
    expect(host.calls).toEqual([]);
  });
});
