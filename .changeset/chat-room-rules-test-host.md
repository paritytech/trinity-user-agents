---
"@parity/truapi-host": minor
---

The test host decides room changes with the core's `chatRoomRule`, the rules the native hosts use, and serves the store
through which the core decides feed updates (`chatFeedStorage`). The host page and `createMockClient` give the rule to
`createMockHost` through the new `chatRoomRule` option and pass the store to the core. With it, a feed update answers
`Refused` with the error a native host gives (`UnknownRoom`, `UnknownMessage`, `DuplicateMessage`, `NotOwner`), and the
mock stores the messages of a room it keeps, readable through `chatRoomMessages(roomId)`, including the messages the
product posted, which later feed updates name by the id `postChatMessage` answered. That id is one no message of the room
holds, and a replacement of a posted message keeps its edit mark. It records only the feed updates it applied.
`storeUserChatMessage(roomId, message)` stores a message of the host's user. A `createRoom` that keeps the configuration
keeps the history, and a delete changes only a room the product hosts.

Without `chatRoomRule`, `createMockHost` records feed updates and answers each one `Applied`.

The host page and `createTestHostServer` take an `executionKind`, `"App"` by default. The core serves Chat only to a
`"Worker"`, so a product in the host page reaches its rooms with `executionKind: "Worker"`.
