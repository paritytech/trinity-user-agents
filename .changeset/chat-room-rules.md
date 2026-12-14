---
"@parity/truapi-host": minor
---

The core holds the rules of the Chat Extension v2 product rooms that a host stores, so iOS, Android and the web host
apply them the same way. The functions are pure and synchronous: a host reads the facts in its own write transaction,
calls the function, and writes the answer.

- `chatFeedLookup` and `decideChatFeedUpdate` decide a feed update. They give the refusal (`UnknownRoom`,
  `UnknownMessage`, `DuplicateMessage`, `NotOwner`) or one write: insert, edit, replace, place or remove a reaction of
  one participant, set the status of a message of the user, delete, nothing, or show only.
- `chatStoredMessageId`, `chatProductMessageId` and `chatStoredMessageCandidates` give the room-scoped ids of the
  messages a product pushes.
- `decideChatRoomConfig` answers the configuration of `createRoom`: unsupported before any change, unchanged without a
  new configuration generation, or the bytes to store, and whether to discard the messages and the preview.
  `decideChatRoomDelete` answers `deleteRoom`.
- `encodeChatRoomConfig`, `decodeChatRoomConfig`, `encodeChatRoomPreview` and `decodeChatRoomPreview` make the stored
  declaration bytes in the layout each host already stores (`ChatDeclarationsLayout`).
- `chatRoomPolicy`, `chatRoomFooterKind`, `chatRoomFooterWrite`, `chatRoomShowsPlaceholder`, `chatListRow` and
  `chatListOrder` give the room policy, the footer, the placeholder, and the chat list row and order.

Swift and Kotlin call them as free functions. The web host calls `chatRoomRule`, which takes a SCALE
`ChatRoomRuleCall` and answers a SCALE `ChatRoomRuleAnswer`.
