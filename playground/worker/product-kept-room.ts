import type {
  CallErrorValue,
  ChatMessage,
  ChatPageAnchor,
  ChatPreviewMessage,
  ChatReactionSummary,
  ProductChatMessagesQueryRequest,
  ProductChatMessagesQueryResponse,
  ProductChatUserActionRequest,
  TrUApiClient,
  VersionedHostChatCreateRoomError,
  VersionedProductChatQueryError,
} from "@parity/truapi";
import { err, ok, type Result } from "neverthrow";
import { RecentIds, type SentStorage } from "./sent-ids";
import {
  PEER,
  USER_ACTIONS_ROOM_SOURCE,
  feedUpdate,
  peerEvent,
  refuse,
  tooLong,
  tooLongForPeer,
  unreachable,
  type PeerEvent,
  type PeerLink,
  type UserActionAnswer,
} from "./user-actions-room";

// The same conversation between two people, each on their own device, in a
// room whose messages each device's product keeps. The worker keeps the
// history in memory for its life, answers the host's pages from it, sends the
// user's actions to the other device, and shows what that device sends with
// feed updates the host does not store. The host keeps no message of the room
// to draw its chat list line from, so the worker sets the room's preview and
// unread badge itself.
export const PRODUCT_KEPT_ROOM_SOURCE = `${USER_ACTIONS_ROOM_SOURCE}-product`;
const ROOM_NAME = "TrUAPI Playground · product conversation";
// Product-scoped local storage key for the ids of the messages of the user
// the worker handed to the other device in this room.
export const PRODUCT_SENT_STORAGE_KEY =
  "truapi-playground.product-conversation.sent";
// A message of the user that moves the messages of the room, to test how a
// host follows the move while the room is open: `!source host` or
// `!source product`.
export const SOURCE_COMMAND = "!source";
// The wait between answering the command and declaring the room again, so
// the host takes the answer before the new configuration restarts its screen.
const SOURCE_SWITCH_DELAY_MS = 300;
// The participant id of the user of this device.
const USER = "user";

export type ProductKeptChat = Pick<
  TrUApiClient["chat"],
  | "createRoom"
  | "registerUserActions"
  | "onUserAction"
  | "onMessagesQuery"
  | "updateFeed"
  | "setRoomPreview"
>;
export type PageAnswer = Result<
  ProductChatMessagesQueryResponse,
  CallErrorValue<VersionedProductChatQueryError>
>;

/**
 * How the room started: `started` answers the host's pages and the user's
 * actions; `unsupported` is a host that does not show rooms whose product
 * keeps their messages.
 */
export type ProductKeptStart = "started" | "unsupported";

/** One message the product keeps, with its place in the history. */
interface Kept {
  /** Grows with each kept message; a page cursor names it. */
  seq: number;
  message: ChatMessage;
}

/**
 * The worker of one device in a conversation whose product keeps the
 * messages.
 *
 * The history lives in memory for the worker's life, so a worker that starts
 * again begins with an empty one. It remembers recent sends and deletions
 * in product storage, subject to the limits of `RecentIds`. Its answer is the
 * message the product keeps; a message the restart took from the history is
 * kept again from the repeat, under its id and time, rather than acknowledged
 * as if the product still had it.
 */
export class ProductKeptRoom {
  readonly #chat: ProductKeptChat;
  readonly #peer: PeerLink;
  #roomId: string | undefined;
  // False while the user moved the room's messages to the host with
  // `!source host`.
  #keepsMessages = true;
  readonly #history: Kept[] = [];
  #nextSeq = 1;
  readonly #sent: RecentIds;
  readonly #deleted: RecentIds;

  constructor(options: {
    chat: ProductKeptChat;
    peer: PeerLink;
    storage?: SentStorage;
  }) {
    this.#chat = options.chat;
    this.#peer = options.peer;
    this.#sent = new RecentIds({
      storage: options.storage,
      key: PRODUCT_SENT_STORAGE_KEY,
    });
    this.#deleted = new RecentIds({
      storage: options.storage,
      key: "truapi-playground.product-conversation.deleted",
    });
  }

  /**
   * Declare the room with `productSource`, and answer its pages and user
   * actions. Declaring it so is all a host needs to send the user's actions:
   * only a room the host stores is registered with `registerUserActions`. A
   * host that refuses the configuration gets no other room in its place.
   */
  async start(): Promise<ProductKeptStart> {
    const created = await this.#declare(true);
    if (created.isErr()) {
      if (refusesConfig(created.error)) return "unsupported";
      throw new Error(
        `Unable to create the product conversation room: ${JSON.stringify(created.error)}`,
      );
    }
    this.#roomId = created.value.roomId;
    await this.#sent.recall(this.#roomId);
    await this.#deleted.recall(this.#roomId);
    this.#chat.onMessagesQuery((request) => this.page(request));
    this.#chat.onUserAction((request) => this.answer(request));
    this.#peer.onEvent((event) => void this.#receive(event));
    return "started";
  }

  /** One page of the history, oldest first, as the host asks for it. */
  async page({
    roomId,
    anchor,
    pageSize,
  }: ProductChatMessagesQueryRequest): Promise<PageAnswer> {
    if (roomId !== this.#roomId) {
      return err({
        tag: "Domain",
        value: { tag: "V2", value: "UnknownRoom" },
      } as const);
    }
    const page = pageOf(this.#history, anchor, pageSize);
    return ok({
      ...page,
      messages: page.messages.map((m) => this.#quoting(m)),
    });
  }

  /**
   * Apply one action of the user, and hand it to the other device first: an
   * action that does not reach it is refused and changes nothing here.
   */
  async answer(
    request: ProductChatUserActionRequest,
  ): Promise<UserActionAnswer> {
    if (request.roomId !== this.#roomId) return refuse({ tag: "UnknownRoom" });
    const source = sourceCommand(request);
    if (source) return this.#move(source);
    // The host keeps what the user does while it stores the messages, and the
    // other device does not hear of it.
    if (!this.#keepsMessages) return ok({ tag: "Acknowledged" });
    if (request.action.tag === "NewMessage") return this.#send(request);
    const event = peerEvent(request);
    if (!event || event.kind === "message") {
      return refuse({ tag: "NotAvailable" });
    }
    const target = this.#find(event.messageId);
    if (!target) return refuse({ tag: "UnknownMessage" });
    const own = target.message.origin.participantId === USER;
    if ((event.kind === "edit" || event.kind === "delete") && !own) {
      return refuse({ tag: "NotAvailable" });
    }
    if (event.kind === "status") return this.#seen(target);
    if (!(await this.#hand(event))) return unreachable(event);
    await this.#apply(event, USER);
    await this.#showPreview();
    return ok({ tag: "Acknowledged" });
  }

  /**
   * Move the messages of the room to `source` once the host took this
   * answer. The worker keeps its history, so the room shows it again when it
   * moves back to the product; the host drops what it stored then.
   */
  #move(source: "host" | "product"): UserActionAnswer {
    const keeps = source === "product";
    if (keeps !== this.#keepsMessages) {
      setTimeout(() => void this.#redeclare(keeps), SOURCE_SWITCH_DELAY_MS);
    }
    return ok({ tag: "Acknowledged" });
  }

  #declare(keeps: boolean) {
    return this.#chat.createRoom({
      roomIdSource: PRODUCT_KEPT_ROOM_SOURCE,
      name: ROOM_NAME,
      config: { productSource: keeps, reactionDetails: false },
    });
  }

  /**
   * Declare the room again with the other source. A room the host stores is
   * registered, so the user's `!source product` still reaches the worker.
   */
  async #redeclare(keeps: boolean): Promise<void> {
    if (keeps === this.#keepsMessages) return;
    // Stop publishing before createRoom can switch updateFeed to SQL.
    this.#keepsMessages = false;
    const declared = await this.#declare(keeps);
    if (declared.isErr()) {
      this.#keepsMessages = !keeps;
      console.error(
        "product conversation room: the host did not move the messages",
        JSON.stringify(declared.error),
      );
      return;
    }
    this.#keepsMessages = keeps;
    if (keeps) {
      await this.#showPreview();
      return;
    }
    const registered = await this.#chat.registerUserActions({
      roomId: declared.value.roomId,
    });
    if (registered.isErr()) {
      console.error(
        "product conversation room: the host stores the messages but sends no user actions",
        JSON.stringify(registered.error),
      );
    }
  }

  /** Keep a message the user sent under the id the host chose for it. */
  async #send(
    request: ProductChatUserActionRequest,
  ): Promise<UserActionAnswer> {
    const event = peerEvent(request);
    if (event?.kind !== "message") return refuse({ tag: "NotAvailable" });
    const kept = this.#find(event.messageId);
    // The host asked again for a message the product keeps already.
    if (kept)
      return ok({ tag: "MessageCreated", value: this.#quoting(kept.message) });
    if (this.#deleted.has(event.messageId)) {
      return ok({ tag: "Acknowledged" });
    }
    // An earlier worker handed it on, and its history went with it: keep it
    // again, so the user's message does not vanish, without handing it on.
    if (this.#sent.has(event.messageId)) {
      return this.#created(this.#keep(event, USER, "Sent"));
    }
    if (event.replyTo && !this.#find(event.replyTo)) {
      return refuse({ tag: "UnknownMessage" });
    }
    if (tooLongForPeer(event.text)) return tooLong();
    if (!(await this.#hand(event))) return unreachable(event);
    await this.#sent.record(event.messageId);
    return this.#created(this.#keep(event, USER, "Sent"));
  }

  async #created(message: ChatMessage): Promise<UserActionAnswer> {
    await this.#showPreview();
    return ok({ tag: "MessageCreated", value: this.#quoting(message) });
  }

  /**
   * The user saw the room up to `target`: each message of the other person
   * up to it is read, which that person's device hears, and the reactions up
   * to it are no longer new.
   */
  async #seen(target: Kept): Promise<UserActionAnswer> {
    const upTo = this.#history.filter((kept) => kept.seq <= target.seq);
    for (const kept of upTo) {
      const { message } = kept;
      if (message.origin.participantId === USER || message.status === "Read")
        continue;
      const receipt: PeerEvent = {
        kind: "status",
        messageId: message.messageId,
        status: "Read",
      };
      if (!(await this.#hand(receipt))) return unreachable(receipt);
      message.status = "Read";
    }
    for (const kept of upTo) {
      for (const reaction of kept.message.reactions) reaction.unseen = false;
    }
    await this.#showPreview();
    return ok({ tag: "Acknowledged" });
  }

  async #hand(event: PeerEvent): Promise<boolean> {
    try {
      await this.#peer.send(event);
      return true;
    } catch (error) {
      console.error(
        "product conversation room: the link did not take an action",
        error,
      );
      return false;
    }
  }

  /**
   * Keep what the other device sends, and show it. The other person writes,
   * edits and deletes only their own messages, and reports receipts only for
   * the user's messages; anything else changes nothing.
   */
  async #receive(event: PeerEvent): Promise<void> {
    const roomId = this.#roomId;
    if (!roomId) return;
    let update = feedUpdate(event);
    if (event.kind === "message") {
      if (this.#deleted.has(event.messageId)) return;
      // The other device sent it again, so its receipt may not have arrived.
      if (this.#find(event.messageId)) {
        await this.#delivered(event.messageId);
        return;
      }
      update = {
        tag: "New",
        value: this.#quoting(this.#keep(event, PEER, "Delivered")),
      };
    } else {
      const target = this.#find(event.messageId);
      const author = target?.message.origin.participantId;
      const allowed =
        event.kind === "reaction" ||
        (event.kind === "status" ? author === USER : author === PEER);
      if (!target || !allowed) {
        console.warn(
          `product conversation room: dropped a ${event.kind} the other device may not make`,
        );
        return;
      }
      await this.#apply(event, PEER);
    }
    if (this.#keepsMessages) {
      const shown = await this.#chat.updateFeed({ roomId, update });
      if (shown.isErr()) {
        console.error(
          `product conversation room: the host did not show a ${event.kind}`,
          JSON.stringify(shown.error),
        );
      }
      await this.#showPreview();
    }
    if (event.kind === "message") await this.#delivered(event.messageId);
  }

  async #delivered(messageId: string): Promise<void> {
    await this.#peer
      .send({ kind: "status", messageId, status: "Delivered" })
      .catch((error: unknown) =>
        console.error(
          "product conversation room: delivery receipt not sent",
          error,
        ),
      );
  }

  /**
   * Show the newest message, the messages of the other person the user has
   * not read and their reactions the user has not seen, in the chat list.
   */
  async #showPreview(): Promise<void> {
    const roomId = this.#roomId;
    // A room the host stores draws its chat list line from what it stores.
    if (!roomId || !this.#keepsMessages) return;
    const newest = this.#history.at(-1)?.message;
    const fromPeer = this.#history.filter(
      ({ message }) => message.origin.participantId !== USER,
    );
    const unread = fromPeer.filter(
      ({ message }) => message.status !== "Read",
    ).length;
    const unseenReactions = this.#history
      .flatMap(({ message }) => message.reactions)
      .filter((reaction) => reaction.unseen).length;
    const shown = await this.#chat.setRoomPreview({
      roomId,
      preview: {
        timestamp: newest?.timestamp,
        badge: { tag: "UnreadCount", value: { count: unread } },
        lastMessage: newest && previewOf(newest),
        unseenReactions,
        pinned: false,
      },
    });
    if (shown.isErr()) {
      console.error(
        "product conversation room: the host did not take the preview",
        JSON.stringify(shown.error),
      );
    }
  }

  #keep(
    event: Extract<PeerEvent, { kind: "message" }>,
    author: string,
    status: ChatMessage["status"],
  ): ChatMessage {
    const message: ChatMessage = {
      messageId: event.messageId,
      origin: { participantId: author },
      timestamp: BigInt(event.at),
      body: { tag: "Text", value: { text: event.text } },
      status,
      reply: event.replyTo ? { messageId: event.replyTo } : undefined,
      reactions: [],
      request: false,
    };
    this.#history.push({ seq: this.#nextSeq++, message });
    return message;
  }

  /** Change a kept message as `event`, made by `participant`, says. */
  async #apply(
    event: Exclude<PeerEvent, { kind: "message" }>,
    participant: string,
  ): Promise<void> {
    const kept = this.#find(event.messageId);
    if (!kept) return;
    const { message } = kept;
    switch (event.kind) {
      case "edit":
        message.body = { tag: "Text", value: { text: event.text } };
        message.editedAt = BigInt(event.at);
        return;
      case "reaction":
        message.reactions = adjustReaction(
          message.reactions,
          event.emoji,
          participant === USER,
          event.placed,
        );
        return;
      case "status":
        if (event.status === "Read" || message.status !== "Read") {
          message.status = event.status;
        }
        return;
      case "delete":
        this.#history.splice(this.#history.indexOf(kept), 1);
        return this.#deleted.record(event.messageId);
    }
  }

  #find(messageId: string): Kept | undefined {
    return this.#history.find((kept) => kept.message.messageId === messageId);
  }

  /**
   * A copy of `message` to give the host. A reply carries the message it
   * quotes as it is now, so the host draws the quote when that message is
   * outside its window; a reply to a deleted message carries no quote.
   */
  #quoting(message: ChatMessage): ChatMessage {
    const copy = structuredClone(message);
    if (!copy.reply) return copy;
    const quoted = this.#find(copy.reply.messageId)?.message;
    copy.reply = quoted
      ? {
          messageId: copy.reply.messageId,
          preview: structuredClone({
            origin: quoted.origin,
            body: quoted.body,
          }),
        }
      : { messageId: copy.reply.messageId };
    return copy;
  }
}

/**
 * One page of `history` for `anchor`. A cursor is the place of a message in
 * the history, so a deleted message does not move the next page.
 */
function pageOf(
  history: readonly Kept[],
  anchor: ChatPageAnchor,
  pageSize: number,
): ProductChatMessagesQueryResponse {
  const cursor =
    anchor.value.cursor === undefined ? undefined : Number(anchor.value.cursor);
  if (anchor.tag === "Before") {
    const older = history.filter(
      (kept) => cursor === undefined || kept.seq < cursor,
    );
    const page = older.slice(-pageSize);
    const first = page[0];
    return {
      messages: page.map((kept) => structuredClone(kept.message)),
      next: first && older.length > page.length ? String(first.seq) : undefined,
    };
  }
  const newer = history.filter(
    (kept) => cursor === undefined || kept.seq > cursor,
  );
  const page = newer.slice(0, pageSize);
  const last = page[page.length - 1];
  return {
    messages: page.map((kept) => structuredClone(kept.message)),
    next: last && newer.length > page.length ? String(last.seq) : undefined,
  };
}

function previewOf(message: ChatMessage): ChatPreviewMessage {
  return {
    messageId: message.messageId,
    origin: message.origin,
    timestamp: message.timestamp,
    body: message.body,
    status: message.status,
    replyTo: message.reply?.messageId,
    editedAt: message.editedAt,
    request: message.request,
  };
}

/** Count a reaction once for each participant, as the host does. */
function adjustReaction(
  reactions: ChatReactionSummary[],
  emoji: string,
  byUser: boolean,
  placed: boolean,
): ChatReactionSummary[] {
  const summary = reactions.find((reaction) => reaction.emoji === emoji);
  if (!summary) {
    return placed
      ? [
          ...reactions,
          { emoji, count: 1, reactedByUser: byUser, unseen: !byUser },
        ]
      : reactions;
  }
  if (byUser && summary.reactedByUser === placed) return reactions;
  const count = placed ? summary.count + 1 : Math.max(summary.count - 1, 0);
  const changed: ChatReactionSummary = {
    ...summary,
    count,
    reactedByUser: byUser ? placed : summary.reactedByUser,
    unseen: !byUser && placed ? true : summary.unseen,
  };
  return count === 0
    ? reactions.filter((reaction) => reaction !== summary)
    : reactions.map((reaction) => (reaction === summary ? changed : reaction));
}

/** Where the user asked to move the messages of the room, if they did. */
function sourceCommand({
  action,
}: ProductChatUserActionRequest): "host" | "product" | undefined {
  if (action.tag !== "NewMessage" || action.value.body.tag !== "Text") {
    return undefined;
  }
  const [command, source] = action.value.body.value.text.trim().split(/\s+/);
  if (command !== SOURCE_COMMAND) return undefined;
  return source === "host" || source === "product" ? source : undefined;
}

function refusesConfig(
  error: CallErrorValue<VersionedHostChatCreateRoomError>,
): boolean {
  return (
    error.tag === "Domain" && error.value.value.tag === "UnsupportedConfig"
  );
}
