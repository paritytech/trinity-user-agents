---
"@parity/truapi-host": minor
---

The core holds the rules of the Chat Extension v2 product rooms that a host stores. The iOS and Android hosts call them
for room configuration and deletion, the stored declaration bytes, the room policy and the chat list. The web test host
calls the configuration and deletion rules. The functions are pure and synchronous: a host reads the facts in its own
write transaction, calls the function, and writes the answer. Feed updates the core decides itself, through the store a
host serves (see `chat-feed-storage`).

- `chatStoredMessageId` and `chatProductMessageId` convert between a product's message id and the room-scoped id a
  host stores.
- `decideChatRoomConfig` answers the configuration of `createRoom`: unsupported before any change, unchanged without a
  new configuration generation, or the bytes to store, and whether to discard the messages and the preview.
  `decideChatRoomDelete` answers `deleteRoom`.
- `encodeChatRoomConfig`, `decodeChatRoomConfig`, `encodeChatRoomPreview` and `decodeChatRoomPreview` make the stored
  declaration bytes in the layout each host already stores (`ChatDeclarationsLayout`).
- `chatRoomPolicy`, `chatRoomFooterKind`, `chatRoomFooterWrite`, `chatRoomPlaceholder`, `chatListRow` and
  `chatListOrder` give the room policy, the footer, the placeholder, and the chat list row and order.

Swift and Kotlin call them as free functions. The WASM core exports `chatRoomRule`, which runs the configuration and
deletion decisions from SCALE bytes; `createMockHost` uses it through its `chatRoomRule`
option. No production web host calls it yet.
