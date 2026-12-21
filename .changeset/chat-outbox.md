---
"@parity/truapi-host": minor
---

On iOS and Android the signed-in account's Chat outbox keeps pending user
messages across restarts. A Worker can receive a message again with the
same id and time and should recognize repeats. The core sends edits and
reactions to a pending message after the product accepts the message.
It does not retry a change whose outcome is unknown.

`NativeChatMessage.outbox` and `NativeProductRoomMessage.outbox` distinguish
pending and failed sends. Hosts can retry a message the core gave up on,
discard a failure or send stale text as a new message. Acceptance into the
outbox is not proof of delivery.
