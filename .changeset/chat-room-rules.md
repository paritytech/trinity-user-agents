---
"@parity/truapi-host": minor
---

The core holds the rules of the Chat Extension v2 product rooms that a host stores. The iOS and Android hosts call them
for the room configuration, the stored declaration bytes and the chat list. The web test host calls the configuration
rule. The functions are pure and synchronous: a host reads the facts in its own write transaction, calls the function,
and writes the answer. Feed updates the core decides itself, through the store a host serves (see `chat-feed-storage`).

- `chatStoredMessageId` and `chatProductMessageId` convert between a product's message id and the room-scoped id a host
  stores.
- `chatRoomConfigDecision` answers the configuration of `createRoom`: unsupported before any change, unchanged without a
  new configuration generation, or the bytes to store, and whether to discard the messages and the preview.
- `decodeChatRoomConfig`, `encodeChatRoomPreview` and `decodeChatRoomPreview` read and make the declaration bytes every
  host stores: the SCALE value of the configuration, and a version byte followed by the SCALE value of the preview.
- `chatListRow` and `chatListOrder` give the chat list row and order. The row carries the declared badge as the
  protocol's `ChatRoomBadge`: none keeps the host's count, a count of zero hides the badge, and an image adds nothing to
  the unread total.

Swift and Kotlin call them as free functions. The WASM core exports `chatRoomRule`, which runs the configuration
decision from SCALE bytes; `createMockHost` uses it through its `chatRoomRule` option. No production web host calls it
yet.
