import type {
  CallErrorValue,
  ChatFeedUpdate,
  ProductChatUserActionRequest,
  ProductChatUserActionResponse,
  TrUApiClient,
  VersionedHostChatUpdateFeedError,
  VersionedProductChatUserActionError,
} from "@parity/truapi";
import { err, ok, type Result } from "neverthrow";
import { RecentIds, type SentStorage } from "./sent-ids";

// A conversation between two people, each on their own device, in a room
// whose messages each host stores. The worker on each device takes the user
// actions of its room, hands them to the other device through a `PeerLink`,
// and writes what the other device sends into its own room.
export const USER_ACTIONS_ROOM_SOURCE = "truapi-playground-user-actions";
const ROOM_NAME = "TrUAPI Playground · conversation";
// The participant id of the person on the other device.
export const PEER = "contact";
// Product-scoped local storage key for the ids of the messages of the user
// the worker handed to the other device, so a worker that starts again does
// not hand one twice.
export const SENT_STORAGE_KEY = "truapi-playground.user-actions.sent";
// The longest text the host of the other device keeps in a message, in UTF-8
// bytes: the core's `CHAT_BODY_MAX_BYTES`. A longer one can never arrive.
export const PEER_TEXT_MAX_BYTES = 16 * 1024;
const UNREACHABLE = "The other device is not reachable.";

/** What one device of the conversation tells the other. */
export type PeerEvent =
  | {
      kind: "message";
      messageId: string;
      text: string;
      replyTo?: string;
      at: number;
    }
  | { kind: "edit"; messageId: string; text: string; at: number }
  | { kind: "reaction"; messageId: string; emoji: string; placed: boolean }
  | { kind: "status"; messageId: string; status: "Delivered" | "Read" }
  | { kind: "delete"; messageId: string };

/** Carries events between the workers of the two devices. */
export interface PeerLink {
  /**
   * Hand one event to the other device. Rejects when the link cannot take
   * it, so the worker refuses the user action that made it.
   */
  send(event: PeerEvent): Promise<void>;
  /** Take each event the other device sends. */
  onEvent(handler: (event: PeerEvent) => void): void;
}

export type UserActionsChat = Pick<
  TrUApiClient["chat"],
  "createRoom" | "registerUserActions" | "onUserAction" | "updateFeed"
>;
export type UserActionAnswer = Result<
  ProductChatUserActionResponse,
  CallErrorValue<VersionedProductChatUserActionError>
>;

/**
 * The worker of one device in the conversation.
 *
 * The host sends a message of the user again under the same id when it did
 * not get the answer, also after this worker or the app starts again. The
 * worker answers a repeat as the first time without handing it on, from the
 * newest ids it keeps in product storage. That narrows repeats, not removes
 * them: a worker that stops after the link took a message and before it kept
 * the id, one whose storage write failed, and an id older than the newest
 * kept hand a repeat on. The other device's room keeps each id once and
 * answers a repeat with its receipt again.
 *
 * A message too long for the other device's host is refused for good. A link
 * that cannot take an event refuses an edit, a reaction or a seen mark, which
 * the host then undoes, and leaves a message open with an error that is not a
 * domain answer, so the host sends it again under its id. An edit or a
 * reaction carries no id, so the worker hands on each one it gets.
 *
 * The relay confirms nothing, so a message the link took can still be lost,
 * for example when the other device is away for more frames than the relay
 * keeps. Only the other device's delivery receipt says it arrived; a sent
 * message without one shows `Sent`, and nothing sends it again.
 */
export class UserActionsRoom {
  readonly #chat: UserActionsChat;
  readonly #peer: PeerLink;
  #roomId: string | undefined;
  readonly #sent: RecentIds;

  constructor(options: {
    chat: UserActionsChat;
    peer: PeerLink;
    storage?: SentStorage;
  }) {
    this.#chat = options.chat;
    this.#peer = options.peer;
    this.#sent = new RecentIds({
      storage: options.storage,
      key: SENT_STORAGE_KEY,
    });
  }

  /**
   * Declare the room, take its user actions, and register it. Answers whether
   * the host sends them; a host that does not keeps sending `MessagePosted`.
   */
  async start(): Promise<boolean> {
    const created = await this.#chat.createRoom({
      roomIdSource: USER_ACTIONS_ROOM_SOURCE,
      name: ROOM_NAME,
      config: { productSource: false, reactionDetails: false },
    });
    if (created.isErr()) {
      throw new Error(
        `Unable to create the conversation room: ${JSON.stringify(created.error)}`,
      );
    }
    this.#roomId = created.value.roomId;
    await this.#sent.recall(this.#roomId);
    const handler = this.#chat.onUserAction((request) => this.answer(request));
    const registered = await this.#chat.registerUserActions({
      roomId: this.#roomId,
    });
    if (registered.isErr()) {
      handler.unsubscribe();
      if (registered.error.tag !== "Unsupported") {
        throw new Error(
          `Unable to register the conversation room: ${JSON.stringify(registered.error)}`,
        );
      }
    }
    this.#peer.onEvent((event) => void this.#receive(event));
    return registered.isOk();
  }

  /**
   * Hand one user action to the other device. The acknowledgement says the
   * link took it, not that the other device has it: that device reports
   * delivery and reading itself. A message handed on before is acknowledged
   * again without going a second time.
   */
  async answer(
    request: ProductChatUserActionRequest,
  ): Promise<UserActionAnswer> {
    if (request.roomId !== this.#roomId) return refuse({ tag: "UnknownRoom" });
    const event = peerEvent(request);
    if (!event) return refuse({ tag: "NotAvailable" });
    if (event.kind === "message" && this.#sent.has(event.messageId)) {
      return ok({ tag: "Acknowledged" });
    }
    if (event.kind === "message" && tooLongForPeer(event.text)) {
      return tooLong();
    }
    try {
      await this.#peer.send(event);
    } catch (error) {
      console.error(
        "conversation room: the link did not take an action",
        error,
      );
      return unreachable(event);
    }
    if (event.kind === "message") await this.#sent.record(event.messageId);
    return ok({ tag: "Acknowledged" });
  }

  async #receive(event: PeerEvent): Promise<void> {
    const roomId = this.#roomId;
    if (!roomId) return;
    const written = await this.#chat.updateFeed({
      roomId,
      update: feedUpdate(event),
    });
    // The room keeps the message already: the other device sent it again,
    // so its receipt may not have arrived. Send it again.
    const repeated =
      event.kind === "message" &&
      written.isErr() &&
      isDuplicateMessage(written.error);
    if (written.isErr() && !repeated) {
      console.error(
        `conversation room: the host refused a ${event.kind} from the other device`,
        JSON.stringify(written.error),
      );
      return;
    }
    if (event.kind === "message") {
      await this.#peer
        .send({
          kind: "status",
          messageId: event.messageId,
          status: "Delivered",
        })
        .catch((error: unknown) =>
          console.error("conversation room: delivery receipt not sent", error),
        );
    }
  }
}

export function refuse(
  error: Extract<VersionedProductChatUserActionError, { tag: "V2" }>["value"],
): UserActionAnswer {
  return err({ tag: "Domain", value: { tag: "V2", value: error } });
}

/** Whether a text is longer than the host of the other device keeps. */
export function tooLongForPeer(text: string): boolean {
  return new TextEncoder().encode(text).length > PEER_TEXT_MAX_BYTES;
}

/** The final refusal of a message too long for the other device. */
export function tooLong(): UserActionAnswer {
  return refuse({
    tag: "Rejected",
    value: { reason: "The message is too long for the other device." },
  });
}

/**
 * The answer to an action the link could not hand on, so nothing reached the
 * other device. A message stays open: an error that is not a domain answer
 * lets a host with an outbox send it again under its id. Any other action is
 * refused, so the host undoes it rather than send it again without an id.
 */
export function unreachable(event: PeerEvent): UserActionAnswer {
  if (event.kind === "message") {
    return err({ tag: "HostFailure", value: { reason: UNREACHABLE } });
  }
  return refuse({ tag: "Rejected", value: { reason: UNREACHABLE } });
}

/** Whether the host refused a `New` because the room holds the message. */
function isDuplicateMessage(
  error: CallErrorValue<VersionedHostChatUpdateFeedError>,
): boolean {
  return error.tag === "Domain" && error.value.value === "DuplicateMessage";
}

/** The event for the other device, or nothing for an action it takes no part in. */
export function peerEvent({
  action,
}: ProductChatUserActionRequest): PeerEvent | undefined {
  switch (action.tag) {
    case "NewMessage": {
      const text = textOf(action.value.body);
      const { messageId, replyTo, timestamp } = action.value;
      if (text === undefined || !messageId) return undefined;
      return {
        kind: "message",
        messageId,
        text,
        ...(replyTo ? { replyTo } : {}),
        at: Number(timestamp ?? BigInt(Date.now())),
      };
    }
    case "EditMessage": {
      const text = textOf(action.value.body);
      if (text === undefined) return undefined;
      return {
        kind: "edit",
        messageId: action.value.messageId,
        text,
        at: Date.now(),
      };
    }
    case "ReactionPlaced":
    case "ReactionRemoved":
      return {
        kind: "reaction",
        messageId: action.value.messageId,
        emoji: action.value.emoji,
        placed: action.tag === "ReactionPlaced",
      };
    case "Seen":
      return {
        kind: "status",
        messageId: action.value.messageId,
        status: "Read",
      };
    case "DeleteMessage":
      return { kind: "delete", messageId: action.value.messageId };
    default:
      return undefined;
  }
}

/** The change one event of the other device makes to this device's room. */
export function feedUpdate(event: PeerEvent): ChatFeedUpdate {
  switch (event.kind) {
    case "message":
      return {
        tag: "New",
        value: {
          messageId: event.messageId,
          origin: { participantId: PEER },
          timestamp: BigInt(event.at),
          body: { tag: "Text", value: { text: event.text } },
          status: "Delivered",
          reply: event.replyTo ? { messageId: event.replyTo } : undefined,
          reactions: [],
          request: false,
        },
      };
    case "edit":
      return {
        tag: "Edited",
        value: {
          messageId: event.messageId,
          body: { tag: "Text", value: { text: event.text } },
          editedAt: BigInt(event.at),
        },
      };
    case "reaction":
      return {
        tag: event.placed ? "ReactionPlaced" : "ReactionRemoved",
        value: {
          messageId: event.messageId,
          participantId: PEER,
          emoji: event.emoji,
        },
      };
    case "status":
      return {
        tag: "StatusChanged",
        value: { messageId: event.messageId, status: event.status },
      };
    case "delete":
      return { tag: "Deleted", value: { messageId: event.messageId } };
  }
}

function textOf(
  body: Extract<
    ProductChatUserActionRequest["action"],
    { tag: "NewMessage" }
  >["value"]["body"],
): string | undefined {
  switch (body.tag) {
    case "Text":
      return body.value.text;
    case "RichText":
      return body.value.text ?? undefined;
    default:
      return undefined;
  }
}
