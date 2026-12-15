---
"@parity/truapi-host": major
---

The core decides each Chat Extension v2 feed update of a room that the host stores: it reads a snapshot of the room
through the host, decides with the chat room rules, and asks the host to write only if the room still reads as that
snapshot. A host that finds the room changed writes nothing and answers the room as it is now; the core decides again
from that, asks for at most two writes, and never sends a write again after an error, because it may have committed.

This changes the native chat callbacks, so every Swift and Kotlin `ChatHostBridge` implementation must change:
`updateFeed(roomId, update, persist)` is gone. A host that serves feed updates sets `servesFeed` to `true` and
implements `readFeed(roomId, read)`, which answers the room snapshot or none for a room the product does not host, and
`applyFeed(roomId, apply)`. A host that keeps the default `servesFeed = false` answers feed updates `Unsupported`, as
the earlier default did. `chatFeedLookup`, `decideChatFeedUpdate` and their lookup, fact and decision types are no
longer exported.

A web host serves the same store with two optional raw callbacks, `readChatFeed` and `applyChatFeed`, passed to the wasm
runtime next to the generated ones, or as the `chatFeedStorage` option of `createWebWorkerPairingHostRuntime`. A web
host without them keeps `updateChatFeed`. `chatRoomRule` no longer answers the feed calls (indices 3 and 4).
`createMockHost` with `chatRoomRule` serves the store as `chatFeedStorage`, and its `updateChatFeed` then throws.
