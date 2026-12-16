import type {
  ChatFeedUpdate,
  HostChatListSubscribeItem,
  RendererNode,
  TrUApiClient,
} from "@parity/truapi";
import type { ResultAsync } from "neverthrow";
import { bytesToHex, hexToBytes } from "@parity/truapi/scale";
import { filter, firstValueFrom, from, timeout } from "rxjs";

/**
 * The on-demand host-store acceptance scenario. It writes only when a tester
 * sends a command from the control chat, and only to its own disposable rooms.
 *
 * The worker cannot see the native chat list, the room or the database, and
 * it cannot tell that the app restarted. A host accepting a call is recorded
 * as an API result; what the screen shows stays pending until the tester
 * confirms or rejects it.
 */
export const HOST_STORE_COMMAND = "!test-host-store";
export const HOST_STORE_FOOTER_TYPE = "truapi-host-store-footer";
export const HOST_STORE_FOOTER_TEXT = "Test footer";
export const HOST_STORE_PLACEHOLDER = "No messages yet";
export const HOST_STORE_MESSAGE_ID = "host-store-hello";
export const HOST_STORE_BADGE_COUNT = 3;
export const HOST_STORE_BADGE_ROOM = {
  source: "truapi-playground-host-store-badge",
  name: "Product Badge Test",
} as const;
export const HOST_STORE_TEST_ROOM = {
  source: "truapi-playground-host-store-test",
  name: "Host Store Test",
} as const;
export const HOST_STORE_COMPARE_ROOM = {
  source: "truapi-playground-host-store-compare",
  name: "Host Store Compare",
} as const;

const FOOTER_PAYLOAD = "0x01";
// The default configuration: the host stores the messages.
const HOST_STORED_ROOM = { productSource: false, reactionDetails: false };
const PIN_AGE_MS = 60 * 60 * 1000;
const ROOM_LIST_TIMEOUT_MS = 10_000;
// Product-scoped local storage key for the ids of the test rooms, the only
// thing that survives a worker restart.
export const HOST_STORE_STORAGE_KEY = "truapi-playground.host-store-test.rooms";
const MAX_ROOM_ID_LENGTH = 256;

export type HostStoreStorage = Pick<
  TrUApiClient["localStorage"],
  "read" | "write" | "clear"
>;

type StoredRooms = {
  test?: string;
  compare?: string;
  deleted?: string;
  badge?: string;
};

export type HostStoreChat = Pick<
  TrUApiClient["chat"],
  | "createRoom"
  | "setRoomMetadata"
  | "setRoomPreview"
  | "setRoomFooter"
  | "updateFeed"
  | "deleteRoom"
  | "listSubscribe"
>;

const STEPS = [
  "setup",
  "new",
  "edit",
  "react",
  "delete",
  "delete-room",
  "recreate",
  "badge",
  "cleanup",
] as const;
type Step = (typeof STEPS)[number];

const CHECKPOINTS = [
  "setup",
  "restart",
  "new",
  "read",
  "edit",
  "react",
  "delete",
  "delete-room",
  "recreate",
  "badge",
] as const;
type Checkpoint = (typeof CHECKPOINTS)[number];

/**
 * Steps a new worker process may run before the restart check: setup and
 * cleanup, and the product badge check, which writes only its own room.
 */
const RESTART_EXEMPT: ReadonlySet<Step> = new Set([
  "setup",
  "badge",
  "cleanup",
]);

/** Report order: each API step next to the checks that follow it. */
const REPORT_ROWS: readonly (Step | Checkpoint)[] = [
  "setup",
  "restart",
  "new",
  "read",
  "edit",
  "react",
  "delete",
  "delete-room",
  "recreate",
  "badge",
  "cleanup",
];

type CallRecord = { call: string; ok: boolean; details: string };
type StepResult = {
  outcome: "accepted" | "failed" | "not run";
  calls: CallRecord[];
  details?: string;
};
type Observation = {
  status: "pending" | "confirmed" | "rejected" | "skipped" | "blocked";
  note?: string;
};

const TEST = HOST_STORE_TEST_ROOM.name;
const COMPARE = HOST_STORE_COMPARE_ROOM.name;
const BADGE_ROOM = HOST_STORE_BADGE_ROOM.name;
const PLACEHOLDER = `"${HOST_STORE_PLACEHOLDER}"`;
const FOOTER = `"${HOST_STORE_FOOTER_TEXT}"`;

/** What the tester checks on screen, one short line each. */
const PROMPTS: Record<Checkpoint, string> = {
  setup: `${TEST} pinned above ${COMPARE}, no badge. Inside: ${PLACEHOLDER} and the ${FOOTER} card, no text field.`,
  restart: `After force-stop and reopen, before any command: same pin, no badge, ${PLACEHOLDER}, ${FOOTER} card.`,
  new: `Do not open ${TEST}. In the chat list it shows unread badge 1. (Opened it first? Reject new.)`,
  read: `Inside: one "Hello" bubble, ${PLACEHOLDER} gone. Back in the chat list: no badge on ${TEST}.`,
  edit: `Same bubble reads "Updated". No second bubble.`,
  react: `One 👍 on that bubble.`,
  delete: `Bubble gone. ${PLACEHOLDER} back, ${FOOTER} card still there.`,
  "delete-room": `${TEST} gone from the chat list.`,
  recreate: `${TEST} back as a fresh room: no pin, no badge, no old message, no ${PLACEHOLDER}, text field (not ${FOOTER}).`,
  badge: `${BADGE_ROOM} shows product badge ${HOST_STORE_BADGE_COUNT} with no messages. ${TEST} unchanged.`,
};

const NEXT: Record<Checkpoint, string> = {
  setup: `Next: force-stop and reopen the app, then ${HOST_STORE_COMMAND} confirm restart. Or go on: ${HOST_STORE_COMMAND} new`,
  restart: `Next: ${HOST_STORE_COMMAND} new`,
  new: `Next: open ${TEST}, read "Hello", go back to the chat list.`,
  read: `Next: ${HOST_STORE_COMMAND} edit`,
  edit: `Next: ${HOST_STORE_COMMAND} react`,
  react: `Next: ${HOST_STORE_COMMAND} delete`,
  delete: `Next: ${HOST_STORE_COMMAND} delete-room`,
  "delete-room": `Next: ${HOST_STORE_COMMAND} recreate`,
  recreate: `Next: ${HOST_STORE_COMMAND} cleanup · optional: ${HOST_STORE_COMMAND} badge`,
  badge: `Next: ${HOST_STORE_COMMAND} cleanup (removes ${BADGE_ROOM} too)`,
};

const SEEN_ICON: Record<Observation["status"], string> = {
  pending: "⏳",
  confirmed: "✅",
  rejected: "❌",
  skipped: "⏭",
  blocked: "⛔",
};
const API_ICON: Record<StepResult["outcome"], string> = {
  accepted: "✅",
  failed: "❌",
  "not run": "⏭",
};

/** A guard stopped the step before it changed anything. */
class NotRun extends Error {}

export class HostStoreTest {
  readonly #chat: HostStoreChat;
  readonly #storage: HostStoreStorage;
  readonly #revision: string;
  readonly #now: () => number;
  readonly #roomListTimeoutMs: number;
  readonly #startedAt: string;

  // Volatile: a new worker process starts with none of this, and reads back
  // only the room ids it stored.
  #busy: Step | undefined;
  #awaiting: Checkpoint | undefined;
  #recalled = false;
  #testRoomId: string | undefined;
  #compareRoomId: string | undefined;
  #badgeRoomId: string | undefined;
  #deletedRoomId: string | undefined;
  #recreatedRoomId: string | undefined;
  #footerRendersAfterRecreate = 0;
  #steps = new Map<Step, StepResult>();
  #observations = new Map<Checkpoint, Observation>([
    ["restart", { status: "pending" }],
  ]);

  constructor(options: {
    chat: HostStoreChat;
    storage: HostStoreStorage;
    revision: string;
    now?: () => number;
    roomListTimeoutMs?: number;
  }) {
    this.#chat = options.chat;
    this.#storage = options.storage;
    this.#revision = options.revision;
    this.#now = options.now ?? Date.now;
    this.#roomListTimeoutMs = options.roomListTimeoutMs ?? ROOM_LIST_TIMEOUT_MS;
    this.#startedAt = new Date(this.#now()).toISOString();
  }

  static isCommand(text: string): boolean {
    return (
      text === HOST_STORE_COMMAND || text.startsWith(`${HOST_STORE_COMMAND} `)
    );
  }

  /** Answers one control chat command. Never throws: failures are replies. */
  async handle(text: string): Promise<string> {
    const [verb = "help", target, ...rest] = text
      .slice(HOST_STORE_COMMAND.length)
      .trim()
      .split(/\s+/)
      .filter(Boolean);
    if (verb === "help") return usage();
    if (verb === "status") return this.status();
    if (verb === "confirm" || verb === "reject" || verb === "skip") {
      return this.#observe(verb, target, rest.join(" "));
    }
    if (isStep(verb)) return this.#run(verb);
    return `Unknown command "${verb}".\n${usage()}`;
  }

  /** The footer card. Served whenever the host asks, with no write. */
  renderFooter(roomId: string): RendererNode {
    if (roomId === this.#recreatedRoomId) this.#footerRendersAfterRecreate += 1;
    return {
      tag: "Column",
      value: {
        modifiers: [],
        props: { horizontalAlignment: "Start", verticalArrangement: "Start" },
        children: [
          text(HOST_STORE_FOOTER_TEXT, "HeadlineLarge"),
          text("TrUAPI Playground host-store footer card", "BodySmallRegular"),
        ],
      },
    };
  }

  /**
   * One table in the style of the Chat diagnosis report. It covers only this
   * worker process: earlier results stay in the chat above it.
   */
  status(): string {
    const rows: string[] = [];
    const api: string[] = [];
    const seen: string[] = [];
    for (const step of REPORT_ROWS) {
      const result = isStep(step) ? this.#steps.get(step) : undefined;
      const observation = isCheckpoint(step)
        ? this.#observations.get(step)
        : undefined;
      if (!result && !observation) continue;
      if (result) api.push(API_ICON[result.outcome]);
      if (observation) seen.push(SEEN_ICON[observation.status]);
      const note = [
        observation?.note,
        result?.outcome === "accepted" ? undefined : shorten(result?.details),
        step === "recreate" && this.#footerRendersAfterRecreate > 0
          ? `host drew ${FOOTER} for the new room ×${this.#footerRendersAfterRecreate}`
          : undefined,
      ].filter(Boolean);
      rows.push(
        `| ${step} | ${result ? API_ICON[result.outcome] : "–"} | ${observation ? SEEN_ICON[observation.status] : "–"} | ${escapeCell(note.join("; "))} |`,
      );
    }
    const header = [
      "## Host Store Test",
      "",
      `Worker ${this.#revision} · this process since ${this.#startedAt.slice(11, 16)} UTC`,
    ];
    if (rows.length === 0) {
      return [
        ...header,
        "",
        "No step in this worker process yet. Earlier results are in the chat above.",
      ].join("\n");
    }
    return [
      ...header,
      "",
      `**Seen: ${tally(seen)} · API: ${tally(api)}**`,
      "",
      "| Step | API | Seen | Note |",
      "| --- | --- | --- | --- |",
      ...rows,
      "",
      "API ✅ = the host accepted the call. Seen = only what you confirmed or rejected.",
    ].join("\n");
  }

  #observe(
    verb: "confirm" | "reject" | "skip",
    target: string | undefined,
    note: string,
  ): string {
    if (!isCheckpoint(target)) {
      return `Unknown check "${target ?? ""}". Checks: ${CHECKPOINTS.join(", ")}.`;
    }
    if (verb === "skip" && target !== "restart") {
      return `Only restart can be skipped.`;
    }
    if (this.#observations.get(target)?.status !== "pending") {
      return `${target} is not waiting for a check. See: ${HOST_STORE_COMMAND} status`;
    }
    const status =
      verb === "confirm"
        ? "confirmed"
        : verb === "reject"
          ? "rejected"
          : "skipped";
    this.#observations.set(target, { status, note: note || undefined });
    if (this.#awaiting === target) this.#awaiting = undefined;
    const lines = [
      `${SEEN_ICON[status]} ${target} ${status}${note ? `: ${note}` : ""}`,
    ];
    if (target === "recreate" && this.#footerRendersAfterRecreate > 0) {
      lines.push(
        `Worker: the host drew ${FOOTER} for the recreated room ×${this.#footerRendersAfterRecreate}, so it kept the old footer.`,
      );
    }
    lines.push(NEXT[target]);
    // Reading the room is a check of its own, with no API step: the host
    // clears its own unread count, and the worker writes nothing for it.
    if (target === "new") {
      this.#observations.set("read", { status: "pending" });
      this.#awaiting = "read";
      lines.push(
        `Check: ${PROMPTS.read}`,
        `Then: ${HOST_STORE_COMMAND} confirm read · or reject read <what you saw>`,
      );
    }
    return lines.join("\n");
  }

  async #run(step: Step): Promise<string> {
    if (this.#busy) {
      return `⏳ ${this.#busy} is still running.`;
    }
    if (this.#awaiting && step !== "cleanup") {
      return [
        `First record ${this.#awaiting}.`,
        `Check: ${PROMPTS[this.#awaiting]}`,
        `Then: ${HOST_STORE_COMMAND} confirm ${this.#awaiting} · or reject ${this.#awaiting} <what you saw>`,
      ].join("\n");
    }
    const restart = this.#observations.get("restart");
    if (restart?.status === "pending" && !RESTART_EXEMPT.has(step)) {
      return [
        "New worker process: check the restart first.",
        `Check: ${PROMPTS.restart}`,
        `Then: ${HOST_STORE_COMMAND} confirm restart · or reject restart <what you saw> · or skip restart`,
      ].join("\n");
    }

    this.#busy = step;
    const calls: CallRecord[] = [];
    try {
      const details = await this.#perform(step, calls);
      this.#steps.set(step, { outcome: "accepted", calls, details });
      return this.#afterStep(step, `✅ ${step} · host accepted: ${details}`);
    } catch (error) {
      const notRun = error instanceof NotRun;
      const details = errorDetails(error);
      this.#steps.set(step, {
        outcome: notRun ? "not run" : "failed",
        calls,
        details,
      });
      if (notRun) return `⏭ ${step} not run: ${details}`;
      if (isCheckpoint(step)) {
        this.#observations.set(step, {
          status: "blocked",
          note: "API step failed",
        });
      }
      return `❌ ${step} failed: ${details}\nCalls: ${describeCalls(calls)}`;
    } finally {
      this.#busy = undefined;
    }
  }

  #afterStep(step: Step, summary: string): string {
    if (
      !RESTART_EXEMPT.has(step) &&
      this.#observations.get("restart")?.status === "pending"
    ) {
      this.#observations.set("restart", {
        status: "skipped",
        note: `${step} ran first`,
      });
    }
    if (!isCheckpoint(step)) return `${summary}\nCheck: ${CLEANUP_PROMPT}`;
    this.#observations.set(step, { status: "pending" });
    this.#awaiting = step;
    return [
      summary,
      `Check: ${PROMPTS[step]}`,
      `Then: ${HOST_STORE_COMMAND} confirm ${step} · or reject ${step} <what you saw>`,
    ].join("\n");
  }

  async #perform(step: Step, calls: CallRecord[]): Promise<string> {
    if (!this.#recalled) await this.#recall(calls);
    switch (step) {
      case "setup":
        return this.#setup(calls);
      case "new":
        await this.#feed(calls, "update_feed New", {
          tag: "New",
          value: {
            messageId: HOST_STORE_MESSAGE_ID,
            origin: { participantId: "product" },
            timestamp: BigInt(this.#now()),
            body: { tag: "Text", value: { text: "Hello" } },
            status: "Sent",
            reactions: [],
            request: false,
          },
        });
        return `"Hello" posted`;
      case "edit":
        await this.#feed(calls, "update_feed Edited", {
          tag: "Edited",
          value: {
            messageId: HOST_STORE_MESSAGE_ID,
            body: { tag: "Text", value: { text: "Updated" } },
            editedAt: BigInt(this.#now()),
          },
        });
        return `edited to "Updated"`;
      case "react":
        await this.#feed(calls, "update_feed ReactionPlaced", {
          tag: "ReactionPlaced",
          value: {
            messageId: HOST_STORE_MESSAGE_ID,
            participantId: "product",
            emoji: "👍",
          },
        });
        return `👍 placed`;
      case "delete":
        await this.#feed(calls, "update_feed Deleted", {
          tag: "Deleted",
          value: { messageId: HOST_STORE_MESSAGE_ID },
        });
        return `message deleted`;
      case "delete-room":
        return this.#deleteRoom(calls);
      case "recreate":
        return this.#recreate(calls);
      case "badge":
        return this.#productBadge(calls);
      case "cleanup":
        return this.#cleanup(calls);
    }
  }

  async #setup(calls: CallRecord[]): Promise<string> {
    // A recorded room the host still lists is never touched again by setup,
    // not even by createRoom, which would rewrite its name and configuration.
    if (
      this.#testRoomId !== undefined &&
      (await this.#listedRooms(calls)).has(this.#testRoomId)
    ) {
      throw new NotRun(
        `${TEST} exists already; nothing written. Continue from your step, or ${HOST_STORE_COMMAND} cleanup and set up again.`,
      );
    }
    const test = await this.#createRoom(calls, HOST_STORE_TEST_ROOM);
    this.#testRoomId = test.roomId;
    if (test.status === "Exists") {
      // Only the id is recorded, so a later step or cleanup can reach it.
      await this.#persist(calls);
      throw new NotRun(
        `${TEST} exists already; only its id was recorded. Continue from your step, or ${HOST_STORE_COMMAND} cleanup and set up again.`,
      );
    }
    // A new setup starts a new run.
    this.#steps = new Map();
    this.#observations = new Map();
    this.#deletedRoomId = undefined;
    this.#recreatedRoomId = undefined;
    this.#footerRendersAfterRecreate = 0;

    // Created second, so without the pin it would sort above the test room.
    const compare = await this.#createRoom(calls, HOST_STORE_COMPARE_ROOM);
    this.#compareRoomId = compare.roomId;
    await this.#persist(calls);
    const now = this.#now();
    await this.#call(calls, "set_room_metadata test", () =>
      this.#chat.setRoomMetadata({
        roomId: test.roomId,
        metadata: {
          name: HOST_STORE_TEST_ROOM.name,
          description: "Disposable TrUAPI Playground room",
          icon: { tag: "Keep" },
          placeholder: HOST_STORE_PLACEHOLDER,
        },
      }),
    );
    await this.#call(calls, "set_room_preview compare (unpinned, newer)", () =>
      this.#chat.setRoomPreview({
        roomId: compare.roomId,
        preview: { timestamp: BigInt(now), unseenReactions: 0, pinned: false },
      }),
    );
    // No badge: the host shows its own unread count, which the new step
    // checks. UnreadCount(0) would hide that count instead.
    await this.#call(calls, "set_room_preview test (pinned, older)", () =>
      this.#chat.setRoomPreview({
        roomId: test.roomId,
        preview: {
          timestamp: BigInt(now - PIN_AGE_MS),
          unseenReactions: 0,
          pinned: true,
        },
      }),
    );
    await this.#call(calls, "set_room_footer test (card)", () =>
      this.#chat.setRoomFooter({
        roomId: test.roomId,
        footer: {
          tag: "Card",
          value: {
            messageType: HOST_STORE_FOOTER_TYPE,
            payload: FOOTER_PAYLOAD,
          },
        },
      }),
    );
    return `rooms, metadata, previews and footer written`;
  }

  /**
   * The product badge override, in a room of its own so the host count of the
   * test room stays untouched. It writes the same room and preview each time.
   */
  async #productBadge(calls: CallRecord[]): Promise<string> {
    const room = await this.#createRoom(calls, HOST_STORE_BADGE_ROOM);
    this.#badgeRoomId = room.roomId;
    await this.#persist(calls);
    await this.#call(calls, "set_room_preview badge (UnreadCount 3)", () =>
      this.#chat.setRoomPreview({
        roomId: room.roomId,
        preview: {
          badge: {
            tag: "UnreadCount",
            value: { count: HOST_STORE_BADGE_COUNT },
          },
          unseenReactions: 0,
          pinned: false,
        },
      }),
    );
    return `${BADGE_ROOM} ${room.status === "New" ? "created" : "found"}, product badge ${HOST_STORE_BADGE_COUNT} written`;
  }

  async #feed(
    calls: CallRecord[],
    label: string,
    update: ChatFeedUpdate,
  ): Promise<void> {
    const roomId = await this.#resolveTestRoom(calls);
    await this.#call(calls, label, () =>
      this.#chat.updateFeed({ roomId, update }),
    );
  }

  async #deleteRoom(calls: CallRecord[]): Promise<string> {
    const roomId = await this.#resolveTestRoom(calls);
    await this.#call(calls, "delete_room test", () =>
      this.#chat.deleteRoom({ roomId }),
    );
    this.#testRoomId = undefined;
    this.#deletedRoomId = roomId;
    await this.#persist(calls);
    try {
      await firstValueFrom(
        from(this.#chat.listSubscribe()).pipe(
          filter((item: HostChatListSubscribeItem) =>
            item.rooms.every((room) => room.roomId !== roomId),
          ),
          timeout({ first: this.#roomListTimeoutMs }),
        ),
      );
    } catch {
      calls.push({
        call: "list_subscribe",
        ok: false,
        details: "still lists the room",
      });
      throw new Error(
        `host accepted delete_room but still lists the room after ${this.#roomListTimeoutMs / 1000} s`,
      );
    }
    calls.push({
      call: "list_subscribe",
      ok: true,
      details: "room left the list",
    });
    return "room deleted, gone from the host room list";
  }

  async #recreate(calls: CallRecord[]): Promise<string> {
    // Same source and the default configuration; no metadata, preview or
    // footer write, so whatever shows came from the host.
    const created = await this.#createRoom(calls, HOST_STORE_TEST_ROOM);
    this.#testRoomId = created.roomId;
    await this.#persist(calls);
    if (created.status !== "New") {
      throw new Error(
        `createRoom returned ${created.status}: the deleted room still exists; nothing recreated`,
      );
    }
    this.#recreatedRoomId = created.roomId;
    this.#footerRendersAfterRecreate = 0;
    if (this.#deletedRoomId === undefined) {
      return "room created again (no recorded id to compare), nothing else written";
    }
    if (created.roomId !== this.#deletedRoomId) {
      throw new Error(
        `expected room id ${this.#deletedRoomId}, got ${created.roomId}`,
      );
    }
    return "same room id, nothing else written";
  }

  /**
   * Deletes the two test rooms by the ids this product recorded, and only when
   * the host still lists them as rooms of this product. It never creates a
   * room to learn an id.
   */
  async #cleanup(calls: CallRecord[]): Promise<string> {
    const listed = await this.#listedRooms(calls);
    const outcome: string[] = [];
    let unknown = false;
    for (const [room, roomId] of [
      [HOST_STORE_TEST_ROOM, this.#testRoomId],
      [HOST_STORE_COMPARE_ROOM, this.#compareRoomId],
    ] as const) {
      if (roomId === undefined) {
        unknown = true;
        outcome.push(`${room.name}: id not recorded, not deleted`);
      } else if (!listed.has(roomId)) {
        outcome.push(`${room.name}: already gone`);
      } else {
        await this.#call(calls, `delete_room ${room.name}`, () =>
          this.#chat.deleteRoom({ roomId }),
        );
        outcome.push(`${room.name}: deleted`);
      }
    }
    // The product badge room exists only after its opt-in check.
    const badgeRoomId = this.#badgeRoomId;
    if (badgeRoomId !== undefined && listed.has(badgeRoomId)) {
      await this.#call(calls, `delete_room ${BADGE_ROOM}`, () =>
        this.#chat.deleteRoom({ roomId: badgeRoomId }),
      );
      outcome.push(`${BADGE_ROOM}: deleted`);
    }
    this.#testRoomId = undefined;
    this.#compareRoomId = undefined;
    this.#badgeRoomId = undefined;
    this.#deletedRoomId = undefined;
    this.#recreatedRoomId = undefined;
    this.#awaiting = undefined;
    await this.#persist(calls);
    const summary = outcome.join("; ");
    return unknown ? `${summary}\n${RECOVERY}` : summary;
  }

  /**
   * The test room by the id this product recorded, if the host still lists it
   * as a room of this product. Without one the step fails before any write.
   */
  async #resolveTestRoom(calls: CallRecord[]): Promise<string> {
    const roomId = this.#testRoomId;
    if (roomId === undefined) {
      throw new Error(
        `no recorded id for ${TEST}; nothing written. ${RECOVERY}`,
      );
    }
    if (!(await this.#listedRooms(calls)).has(roomId)) {
      throw new Error(
        `the host no longer lists ${TEST}; nothing written. Run ${HOST_STORE_COMMAND} cleanup, then setup.`,
      );
    }
    return roomId;
  }

  /** The rooms the host lists for this product as their host. Read only. */
  async #listedRooms(calls: CallRecord[]): Promise<Set<string>> {
    try {
      const item = await firstValueFrom(
        from(this.#chat.listSubscribe()).pipe(
          timeout({ first: this.#roomListTimeoutMs }),
        ),
      );
      calls.push({ call: "list_subscribe", ok: true, details: "read" });
      return new Set(
        item.rooms
          .filter((room) => room.participatingAs === "RoomHost")
          .map((room) => room.roomId),
      );
    } catch (error) {
      calls.push({
        call: "list_subscribe",
        ok: false,
        details: errorDetails(error),
      });
      throw new Error("the host room list did not answer; nothing written");
    }
  }

  /** Reads back the room ids an earlier worker process recorded. Read only. */
  async #recall(calls: CallRecord[]): Promise<void> {
    const result = await this.#storage.read({ key: HOST_STORE_STORAGE_KEY });
    if (result.isErr()) {
      calls.push({
        call: "local_storage read",
        ok: false,
        details: stringify(result.error),
      });
      return;
    }
    this.#recalled = true;
    const stored = parseStoredRooms(result.value.value);
    this.#testRoomId ??= stored.test;
    this.#compareRoomId ??= stored.compare;
    this.#deletedRoomId ??= stored.deleted;
    this.#badgeRoomId ??= stored.badge;
    calls.push({
      call: "local_storage read",
      ok: true,
      details: result.value.value === undefined ? "nothing recorded" : "read",
    });
  }

  async #persist(calls: CallRecord[]): Promise<void> {
    const rooms: StoredRooms = {
      test: this.#testRoomId,
      compare: this.#compareRoomId,
      deleted: this.#deletedRoomId,
      badge: this.#badgeRoomId,
    };
    if (Object.values(rooms).every((roomId) => roomId === undefined)) {
      await this.#call(calls, "local_storage clear", () =>
        this.#storage.clear({ key: HOST_STORE_STORAGE_KEY }),
      );
      return;
    }
    const value = bytesToHex(new TextEncoder().encode(JSON.stringify(rooms)));
    await this.#call(calls, "local_storage write", () =>
      this.#storage.write({ key: HOST_STORE_STORAGE_KEY, value }),
    );
  }

  async #createRoom(
    calls: CallRecord[],
    room: { source: string; name: string },
  ): Promise<{ roomId: string; status: "New" | "Exists" }> {
    const label = `create_room ${room.name}`;
    const result = await this.#chat.createRoom({
      roomIdSource: room.source,
      name: room.name,
      config: HOST_STORED_ROOM,
    });
    if (result.isErr()) {
      calls.push({ call: label, ok: false, details: stringify(result.error) });
      throw new Error(`${label} refused: ${stringify(result.error)}`);
    }
    calls.push({ call: label, ok: true, details: result.value.status });
    return result.value;
  }

  async #call(
    calls: CallRecord[],
    label: string,
    run: () => ResultAsync<undefined, unknown>,
  ): Promise<void> {
    const result = await run();
    if (result.isErr()) {
      const details = stringify(result.error);
      calls.push({ call: label, ok: false, details });
      throw new Error(`${label} refused: ${details}`);
    }
    calls.push({ call: label, ok: true, details: "accepted" });
  }
}

const CLEANUP_PROMPT = `${TEST}, ${COMPARE} and ${BADGE_ROOM} gone from the chat list.`;

const RECOVERY = `Recover: ${HOST_STORE_COMMAND} setup (records the id if ${TEST} exists, or sets it up again).`;

/** The recorded ids, or none when the record is missing or malformed. */
function parseStoredRooms(value: string | undefined): StoredRooms {
  if (value === undefined) return {};
  try {
    const parsed: unknown = JSON.parse(
      new TextDecoder().decode(hexToBytes(value)),
    );
    if (typeof parsed !== "object" || parsed === null) return {};
    const record = parsed as Record<string, unknown>;
    const roomId = (field: string): string | undefined => {
      const candidate = record[field];
      return typeof candidate === "string" &&
        candidate.length > 0 &&
        candidate.length <= MAX_ROOM_ID_LENGTH
        ? candidate
        : undefined;
    };
    return {
      test: roomId("test"),
      compare: roomId("compare"),
      deleted: roomId("deleted"),
      badge: roomId("badge"),
    };
  } catch {
    return {};
  }
}

function usage(): string {
  return [
    "Host Store Test · send commands here:",
    "setup → restart → new → read → edit → react → delete → delete-room → recreate → cleanup",
    `Optional, any time: ${HOST_STORE_COMMAND} badge (product badge ${HOST_STORE_BADGE_COUNT} in a separate room)`,
    `Run a step: ${HOST_STORE_COMMAND} setup`,
    `Record what you saw: ${HOST_STORE_COMMAND} confirm setup · or reject setup <what you saw>`,
    `Also: ${HOST_STORE_COMMAND} skip restart · ${HOST_STORE_COMMAND} status`,
  ].join("\n");
}

/** Nonzero counts of each icon, in first-seen order: "3 ✅ · 1 ❌". */
function tally(icons: string[]): string {
  if (icons.length === 0) return "none";
  const counts = new Map<string, number>();
  for (const icon of icons) counts.set(icon, (counts.get(icon) ?? 0) + 1);
  return [...counts].map(([icon, count]) => `${count} ${icon}`).join(" · ");
}

function shorten(value: string | undefined): string | undefined {
  return value && value.length > 120 ? `${value.slice(0, 117)}...` : value;
}

function escapeCell(value: string): string {
  return value.replace(/\s+/g, " ").replace(/\|/g, "\\|").trim();
}

function describeCalls(calls: CallRecord[]): string {
  if (calls.length === 0) return "none";
  return calls
    .map(({ call, ok, details }) => `${ok ? "✓" : "✕"} ${call}: ${details}`)
    .join(", ");
}

function isStep(value: string): value is Step {
  return (STEPS as readonly string[]).includes(value);
}

function isCheckpoint(value: string | undefined): value is Checkpoint {
  return (CHECKPOINTS as readonly (string | undefined)[]).includes(value);
}

function errorDetails(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

function stringify(value: unknown): string {
  return JSON.stringify(value, (_key, item: unknown) =>
    typeof item === "bigint" ? item.toString() : item,
  );
}

function text(
  value: string,
  style: "HeadlineLarge" | "BodySmallRegular",
): RendererNode {
  return {
    tag: "Text",
    value: {
      modifiers: [],
      props: { style },
      children: [{ tag: "String", value: { text: value } }],
    },
  };
}
