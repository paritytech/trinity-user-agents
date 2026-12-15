---
"@parity/truapi-host": minor
---

The core holds the rules of the Chat Extension v2 product rooms that a host stores. The iOS and Android hosts call them
for feed updates, room configuration, the stored declaration bytes and the chat list. The web test host calls the feed
and configuration rules. The functions are pure and synchronous: a host reads the facts in its own write transaction,
calls the function, and writes the answer.

- `prepareChatFeedUpdate` and `chatFeedDecision` decide a feed update. The prepared update names the pushed and the bare
  stored id of the message and of the message it replies to. The decision gives the refusal (`UnknownRoom`,
  `UnknownMessage`, `DuplicateMessage`, `NotOwner`) or one write: insert, edit, replace, place or remove a reaction of
  one participant, set the status of a message of the user, delete, nothing, or show only.
- `chatProductMessageId` gives the id under which the product knows a stored message.
- `chatRoomConfigDecision` answers the configuration of `createRoom`: unsupported before any change, unchanged without a
  new configuration generation, or the bytes to store, and whether to discard the messages and the preview.
- `decodeChatRoomConfig`, `encodeChatRoomPreview` and `decodeChatRoomPreview` read and make the declaration bytes every
  host stores: the SCALE value of the configuration, and a version byte followed by the SCALE value of the preview.
- `chatListRow` and `chatListOrder` give the chat list row and order. The row carries the badge the product declared;
  without one, the host keeps its own unread count.

Swift and Kotlin call them as free functions. The WASM core exports `chatRoomRule`, which runs the feed preparation and
the feed and configuration decisions from SCALE bytes; `createMockHost` uses it through its `chatRoomRule` option. No
production web host calls it yet.
