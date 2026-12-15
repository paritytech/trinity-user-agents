---
"@parity/truapi": minor
"@parity/truapi-host": minor
---

A host answers a feed update with a `ChatFeedOutcome`, not a `ChatRoomChangeOutcome`: `Applied`; `Refused` with the
`HostChatUpdateFeedError` that names why it did not apply the update, which the product receives as its error; or
`Unsupported` for a host that does not serve feed updates, which the product receives as `Unsupported`.
The web callback `updateChatFeed` and `ChatPlatform::update_chat_feed`, which serve a host without a feed store, return
it, and throw only for a failure of the host, which the product receives as `HostFailure`. Their defaults answer
`Unsupported`. The Swift and Kotlin bridges serve feed updates through a feed store (see `chat-feed-storage`). A preview and a delete
answer a `ChatRoomChangeOutcome`.

The core bounds the v2 chat fields that a host draws. A message has at most 64 reaction summaries, a room description
or placeholder is at most 1 KiB, and a HOP file has a size from 1 byte to 128 MiB. A field over a bound fails the call
with `MalformedFrame` before the host sees it.

A feed update or a preview can carry a contact event, a call or a payment. The core passes these records to the host
unchanged, and the host decides how to show them.
