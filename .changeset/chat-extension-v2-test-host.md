---
"@parity/truapi-host": minor
---

The test host serves the Chat Extension v2 callbacks: `createMockHost` keeps what a product declares for each room (the
configuration of `createRoom`, the metadata, the preview and the feed updates), readable through
`chatRoomDeclarations(roomId)` as on the Rust `MockPlatform`. Each feed update is a `ChatFeedRecord`: the update, and
whether the host had to store it. The test host answers `"Applied"` to each metadata change, preview and delete, and to
each feed update when it has no `chatRoomRule`.

A `createRoom` that changes `productSource` drops the messages, the feed updates and the preview of the room. A delete
removes the room from the room list, with its messages and its declarations.

`createMockClient` takes an `executionKind`, `"App"` by default, so a unit test can open its product as the `"Worker"`
that the core serves Chat to.

A `testStack` takes `hopNodes`, the HOP node URLs that chat media may name, as a descriptor's `hop` service writes them.
A test stack without them lists none, and the core refuses every HOP media item on it, as on a stack whose descriptor
lists no `hop` service.
