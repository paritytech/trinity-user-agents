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
// The rules are pure and synchronous. A host reads its facts, calls a rule and
// writes the answer with no `await` in between, so no other call changes the
// facts before the write.

import {
  ChatFeedUpdate,
  ChatMessageStatus,
  ChatRoomConfig,
  HostChatUpdateFeedError,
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

/** The kind of a feed update, with the values of it that the decision uses. */
export type ChatFeedChange =
  | { tag: "New"; value?: undefined }
  | { tag: "Edited"; value: { editedAt: bigint } }
  | { tag: "ReactionPlaced"; value: { participantId: string; emoji: string } }
  | { tag: "ReactionRemoved"; value: { participantId: string; emoji: string } }
  | { tag: "StatusChanged"; value: { status: ChatMessageStatus } }
  | { tag: "Replaced"; value?: undefined }
  | { tag: "Deleted"; value?: undefined };

/**
 * The two ids under which a room can store a message a product names: a
 * host looks for `pushedId` first, then for `bareId`.
 */
export interface ChatStoredMessageIds {
  /** The id of a message the product pushed. `New` stores it under this. */
  pushedId: string;
  /** The id of a message the host made: the product's id itself. */
  bareId: string;
}

/** What a host reads before it decides a feed update. */
export interface ChatFeedLookup {
  change: ChatFeedChange;
  /** The message the update names. */
  target: ChatStoredMessageIds;
  /** The message a `New` or `Replaced` message replies to. */
  replyTo?: ChatStoredMessageIds;
  namesTheUser: boolean;
}

/** Who wrote a message the host stores. */
export type ChatMessageAuthor = "User" | "Product" | "Other";

/** A message the host found at one of the ids of a lookup. */
export interface ChatStoredMessage {
  storedId: string;
  author: ChatMessageAuthor;
}

/** What the host read inside its write, for one feed update. */
export interface ChatFeedFacts {
  persist: boolean;
  roomExists: boolean;
  target?: ChatStoredMessage;
  /** The first id of the lookup's `replyTo` that the room holds. */
  replyTargetId?: string;
}

/** The change one feed update makes to the store of a host. */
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

/** What a host does with one feed update. */
export type ChatFeedDecision =
  | { tag: "Refuse"; value: { error: HostChatUpdateFeedError } }
  | { tag: "Apply"; value: { write: ChatFeedWrite } };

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

/** What a host does with `deleteChatRoom`. */
export type ChatRoomDeleteDecision = "Delete" | "NothingToDelete";

const reaction = scale.Struct({
  participantId: scale.str,
  emoji: scale.str,
});

const ChatFeedChangeCodec = scale.TaggedUnion({
  New: scale._void,
  Edited: scale.Struct({ editedAt: scale.u64 }),
  ReactionPlaced: reaction,
  ReactionRemoved: reaction,
  StatusChanged: scale.Struct({ status: ChatMessageStatus }),
  Replaced: scale._void,
  Deleted: scale._void,
}) as Codec<ChatFeedChange>;

const ChatStoredMessageIdsCodec = scale.Struct({
  pushedId: scale.str,
  bareId: scale.str,
}) as Codec<ChatStoredMessageIds>;

const ChatFeedLookupCodec = scale.Struct({
  change: ChatFeedChangeCodec,
  target: ChatStoredMessageIdsCodec,
  replyTo: scale.Option(ChatStoredMessageIdsCodec),
  namesTheUser: scale.bool,
}) as Codec<ChatFeedLookup>;

const ChatStoredMessageCodec = scale.Struct({
  storedId: scale.str,
  author: scale.Status("User", "Product", "Other"),
}) as Codec<ChatStoredMessage>;

const ChatFeedFactsCodec = scale.Struct({
  persist: scale.bool,
  roomExists: scale.bool,
  target: scale.Option(ChatStoredMessageCodec),
  replyTargetId: scale.Option(scale.str),
}) as Codec<ChatFeedFacts>;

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

const ChatFeedDecisionCodec = scale.TaggedUnion({
  Refuse: scale.Struct({ error: HostChatUpdateFeedError }),
  Apply: scale.Struct({ write: ChatFeedWriteCodec }),
}) as Codec<ChatFeedDecision>;

const ChatRoomConfigDecisionCodec = scale.TaggedUnion({
  Unsupported: scale._void,
  Unchanged: scale._void,
  Store: scale.Struct({ config: scale.Bytes(), discardHistory: scale.bool }),
}) as Codec<ChatRoomConfigDecision>;

/** The four rule calls, at the indices `call.rs` pins. */
const ChatRoomRuleCallCodec = scale.indexedTaggedUnion({
  FeedLookup: [
    3,
    scale.Struct({ chatKey: scale.str, update: ChatFeedUpdate }),
  ] as const,
  DecideFeedUpdate: [
    4,
    scale.Struct({ lookup: ChatFeedLookupCodec, facts: ChatFeedFactsCodec }),
  ] as const,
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
  DecideRoomDelete: [6, scale.Struct({ hostedByProduct: scale.bool })] as const,
});

/** The answers to those calls, at the index of their call. */
const ChatRoomRuleAnswerCodec = scale.indexedTaggedUnion({
  FeedLookup: [3, ChatFeedLookupCodec] as const,
  DecideFeedUpdate: [4, ChatFeedDecisionCodec] as const,
  DecideRoomConfig: [5, ChatRoomConfigDecisionCodec] as const,
  DecideRoomDelete: [6, scale.Status("Delete", "NothingToDelete")] as const,
});

type RuleCall = Parameters<typeof ChatRoomRuleCallCodec.enc>[0];

interface RuleAnswers {
  FeedLookup: ChatFeedLookup;
  DecideFeedUpdate: ChatFeedDecision;
  DecideRoomConfig: ChatRoomConfigDecision;
  DecideRoomDelete: ChatRoomDeleteDecision;
}

/** The rules a host calls, each answered by the core. */
export interface ChatRoomRules {
  /** What to read to decide `update` in the room with chat key `chatKey`. */
  feedLookup(chatKey: string, update: ChatFeedUpdate): ChatFeedLookup;
  /** Decide one feed update from its lookup and the facts read. */
  decideFeedUpdate(
    lookup: ChatFeedLookup,
    facts: ChatFeedFacts,
  ): ChatFeedDecision;
  /** Decide the configuration that `createChatRoom` asks for. */
  decideRoomConfig(
    stored: Uint8Array | undefined,
    requested: ChatRoomConfig,
    support: ChatHostRoomSupport,
    layout: ChatDeclarationsLayout,
  ): ChatRoomConfigDecision;
  /** Decide `deleteChatRoom`. */
  decideRoomDelete(hostedByProduct: boolean): ChatRoomDeleteDecision;
}

/** Typed calls over the core's `chatRoomRule` export. */
export function chatRoomRules(rule: ChatRoomRule): ChatRoomRules {
  function call<Tag extends RuleCall["tag"]>(
    request: Extract<RuleCall, { tag: Tag }>,
  ): RuleAnswers[Tag] {
    const answer = ChatRoomRuleAnswerCodec.dec(
      rule(ChatRoomRuleCallCodec.enc(request)),
    );
    if (answer.tag !== request.tag) {
      throw new Error(
        `chatRoomRule answered ${answer.tag} to a ${request.tag} call`,
      );
    }
    return answer.value as RuleAnswers[Tag];
  }

  return {
    feedLookup: (chatKey, update) =>
      call({ tag: "FeedLookup", value: { chatKey, update } }),
    decideFeedUpdate: (lookup, facts) =>
      call({ tag: "DecideFeedUpdate", value: { lookup, facts } }),
    decideRoomConfig: (stored, requested, support, layout) =>
      call({
        tag: "DecideRoomConfig",
        value: { stored, requested, support, layout },
      }),
    decideRoomDelete: (hostedByProduct) =>
      call({ tag: "DecideRoomDelete", value: { hostedByProduct } }),
  };
}
