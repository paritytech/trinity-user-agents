---
"@parity/truapi-host": minor
---

A `postMessage` to a room whose product keeps its messages (`productSource`)
fails with `Denied`: the product sends those messages with `updateFeed`. The
core reads the room the product names before each posted message (`chatRoom`
on the web, `room` in the native hosts), so a host answers `Unknown` for a room
it does not know, and the message then reaches the host as before.
