// The rules of the product rooms that a host stores, as the core's WASM export
// `chatRoomRule` runs them.
//
// The rules live in `truapi::host_logic::chat_rooms`. The export takes one
// SCALE rule call and answers one SCALE answer, at the indices that
// `host_logic/chat_rooms/call.rs` pins. The codecs below give the layout of
// those host-internal types, which codegen does not emit; the protocol types
// inside them use the generated codecs. A field or variant order here is the
// order of the Rust type, so it must follow `call.rs` and the files it names.
//
// The room rules are pure and synchronous. A host reads its facts, calls a
// rule and writes the answer with no `await` in between, so no other call
// changes the facts before the write.
//
// The core decides feed updates itself, through the store a host passes as
// `readChatFeed` and `applyChatFeed` (see `ChatFeedStorageCallbacks`).

import {
  ChatFeedUpdate,
  ChatMessageStatus,
  ChatRoomConfig,
  scale,
} from "@parity/truapi";
import type { Codec } from "@parity/truapi";

/** The core's `chatRoomRule` export: SCALE call in, SCALE answer out. */
export type ChatRoomRule = (call: Uint8Array) => Uint8Array;

/**
 * The `chatRoomRule` export of a loaded core bundle. Throws for a bundle
 * built before the export existed.
 */
export function requireChatRoomRule(glue: {
  chatRoomRule?: ChatRoomRule;
}): ChatRoomRule {
  if (!glue.chatRoomRule) {
    throw new Error(
      "the core bundle has no chatRoomRule export; rebuild it with `make wasm`",
    );
  }
  return glue.chatRoomRule;
}

/** Who wrote a message the host stores. */
export type ChatMessageAuthor = "User" | "Product" | "Other";

/** A message the host holds at one id. */
export interface ChatStoredMessage {
  storedId: string;
  author: ChatMessageAuthor;
}

/** The change one feed update makes to the store of a host, as the core decided it. */
export type ChatFeedWrite =
  | { tag: "Insert"; value: { storedId: string; replyTo?: string } }
  | { tag: "Edit"; value: { storedId: string; editedAt: bigint } }
  | { tag: "Replace"; value: { storedId: string; replyTo?: string } }
  | {
      tag: "PlaceReaction";
      value: { storedId: string; participantId: string; emoji: string };
    }
  | {
      tag: "RemoveReaction";
      value: { storedId: string; participantId: string; emoji: string };
    }
  | { tag: "SetStatus"; value: { storedId: string; status: ChatMessageStatus } }
  | { tag: "Delete"; value: { storedId: string } }
  | { tag: "Nothing"; value?: undefined }
  | { tag: "ShowOnly"; value?: undefined };

/** The parts of a room configuration that a host can keep. */
export interface ChatHostRoomSupport {
  productSource: boolean;
  reactionDetails: boolean;
}

/** The layout of the declaration bytes that a host stores. */
export type ChatDeclarationsLayout = "Wire" | "AndroidRoom";

/** What a host does with the configuration of `createChatRoom`. */
export type ChatRoomConfigDecision =
  | { tag: "Unsupported"; value?: undefined }
  | { tag: "Unchanged"; value?: undefined }
  | { tag: "Store"; value: { config: Uint8Array; discardHistory: boolean } };

const ChatStoredMessageCodec = scale.Struct({
  storedId: scale.str,
  author: scale.Status("User", "Product", "Other"),
}) as Codec<ChatStoredMessage>;

const reactionWrite = scale.Struct({
  storedId: scale.str,
  participantId: scale.str,
  emoji: scale.str,
});

const ChatFeedWriteCodec = scale.TaggedUnion({
  Insert: scale.Struct({
    storedId: scale.str,
    replyTo: scale.Option(scale.str),
  }),
  Edit: scale.Struct({ storedId: scale.str, editedAt: scale.u64 }),
  Replace: scale.Struct({
    storedId: scale.str,
    replyTo: scale.Option(scale.str),
  }),
  PlaceReaction: reactionWrite,
  RemoveReaction: reactionWrite,
  SetStatus: scale.Struct({ storedId: scale.str, status: ChatMessageStatus }),
  Delete: scale.Struct({ storedId: scale.str }),
  Nothing: scale._void,
  ShowOnly: scale._void,
}) as Codec<ChatFeedWrite>;

const ChatRoomConfigDecisionCodec = scale.TaggedUnion({
  Unsupported: scale._void,
  Unchanged: scale._void,
  Store: scale.Struct({ config: scale.Bytes(), discardHistory: scale.bool }),
}) as Codec<ChatRoomConfigDecision>;

/** The rule call, at the index `call.rs` pins. Indices 3, 4 and 6 are retired. */
const ChatRoomRuleCallCodec = scale.indexedTaggedUnion({
  DecideRoomConfig: [
    5,
    scale.Struct({
      stored: scale.Option(scale.Bytes()),
      requested: ChatRoomConfig,
      support: scale.Struct({
        productSource: scale.bool,
        reactionDetails: scale.bool,
      }),
      layout: scale.Status("Wire", "AndroidRoom"),
    }),
  ] as const,
});

/** The answer to that call, at the index of its call. */
const ChatRoomRuleAnswerCodec = scale.indexedTaggedUnion({
  DecideRoomConfig: [5, ChatRoomConfigDecisionCodec] as const,
});

/** The rules a host calls, each answered by the core. */
export interface ChatRoomRules {
  /** Decide the configuration that `createChatRoom` asks for. */
  decideRoomConfig(
    stored: Uint8Array | undefined,
    requested: ChatRoomConfig,
    support: ChatHostRoomSupport,
    layout: ChatDeclarationsLayout,
  ): ChatRoomConfigDecision;
}

/** Typed calls over the core's `chatRoomRule` export. */
export function chatRoomRules(rule: ChatRoomRule): ChatRoomRules {
  return {
    decideRoomConfig: (stored, requested, support, layout) => {
      const answer = ChatRoomRuleAnswerCodec.dec(
        rule(
          ChatRoomRuleCallCodec.enc({
            tag: "DecideRoomConfig",
            value: { stored, requested, support, layout },
          }),
        ),
      );
      return answer.value;
    },
  };
}

/**
 * The id under which a host stores a message that a product pushed to a
 * room, as `chat_stored_message_id` in `host_logic/chat_rooms/message_id.rs`
 * makes it: `<chatKey>/<messageId>`.
 */
export function chatStoredMessageId(
  chatKey: string,
  messageId: string,
): string {
  return `${chatKey}/${messageId}`;
}

/** The messages a host reads for one feed update, by the ids the product gave. */
export interface ChatFeedRead {
  messageId: string;
  /** The message a `New` or `Replaced` message replies to. */
  replyTo?: string;
}

/** The messages a room holds at the two ids of one product message id. */
export interface ChatFeedMatches {
  /** The message at `<chatKey>/<id>`. */
  pushed?: ChatStoredMessage;
  /** The message at the product's id itself. */
  bare?: ChatStoredMessage;
}

/**
 * What the host holds for one `ChatFeedRead`, at one moment, in a room the
 * product hosts. A store answers `undefined` for a room the product does not
 * host.
 */
export interface ChatFeedRoomSnapshot {
  chatKey: string;
  /** The room's configuration, as the host keeps it now, stores its messages. */
  persist: boolean;
  target: ChatFeedMatches;
  replyTo: ChatFeedMatches;
}

/** A write the host makes only if the room still reads as `expected`. */
export interface ChatFeedApply {
  read: ChatFeedRead;
  expected: ChatFeedRoomSnapshot | undefined;
  write: ChatFeedWrite;
  /** The update, whose body the write stores. */
  update: ChatFeedUpdate;
}

/** What the host did with a `ChatFeedApply`. */
export type ChatFeedApplyOutcome =
  | { tag: "Committed"; value?: undefined }
  | { tag: "Changed"; value: { current: ChatFeedRoomSnapshot | undefined } };

/** SCALE layout of `ChatFeedRead`. */
export const ChatFeedReadCodec = scale.Struct({
  messageId: scale.str,
  replyTo: scale.Option(scale.str),
}) as Codec<ChatFeedRead>;

const ChatFeedMatchesCodec = scale.Struct({
  pushed: scale.Option(ChatStoredMessageCodec),
  bare: scale.Option(ChatStoredMessageCodec),
}) as Codec<ChatFeedMatches>;

/** SCALE layout of an optional `ChatFeedRoomSnapshot`, as `feed_storage.rs` declares it. */
export const ChatFeedSnapshotCodec = scale.Option(
  scale.Struct({
    chatKey: scale.str,
    persist: scale.bool,
    target: ChatFeedMatchesCodec,
    replyTo: ChatFeedMatchesCodec,
  }),
) as Codec<ChatFeedRoomSnapshot | undefined>;

/** SCALE layout of `ChatFeedApply`. */
export const ChatFeedApplyCodec = scale.Struct({
  read: ChatFeedReadCodec,
  expected: ChatFeedSnapshotCodec,
  write: ChatFeedWriteCodec,
  update: ChatFeedUpdate,
}) as Codec<ChatFeedApply>;

/** SCALE layout of `ChatFeedApplyOutcome`. */
export const ChatFeedApplyOutcomeCodec = scale.TaggedUnion({
  Committed: scale._void,
  Changed: scale.Struct({ current: ChatFeedSnapshotCodec }),
}) as Codec<ChatFeedApplyOutcome>;

/**
 * The store through which the core decides feed updates, as raw callbacks a
 * host passes to the wasm runtime next to the generated ones. Each takes the
 * SCALE product context, the room id and a SCALE `ChatFeedRead` or
 * `ChatFeedApply`, and resolves to a SCALE optional `ChatFeedRoomSnapshot` or
 * `ChatFeedApplyOutcome`.
 *
 * `applyChatFeed` reads the room again and compares it with `expected` in the
 * same step as the write: it writes nothing and answers `Changed` when they
 * differ. A host that passes neither keeps feed updates on `updateChatFeed`.
 */
export interface ChatFeedStorageCallbacks {
  /** Request `Nothing` writes to record accepted updates in the feed history. */
  recordChatFeedNoOps?: boolean;
  readChatFeed(
    product: Uint8Array,
    roomId: string,
    read: Uint8Array,
  ): Promise<Uint8Array>;
  applyChatFeed(
    product: Uint8Array,
    roomId: string,
    apply: Uint8Array,
  ): Promise<Uint8Array>;
}
