---
"@parity/trinity-stack": patch
---

A reader starts an unsigned stack from its stored copy, at any `sequence`, when the server served that copy after a
reader on the store had the same build copy or one with a higher `sequence`. The server of an unsigned stack may serve
an older descriptor, and the reader takes it. Starting from the build copy again made a host that refreshes at start
fetch the older copy and ask for a restart on every launch. Against any other build copy the higher `sequence` wins, as
for a signed stack. The stored record keeps the `sequence` and content hash of that build copy, and a record without
them is compared by `sequence` alone.
