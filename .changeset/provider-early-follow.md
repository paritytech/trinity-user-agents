---
"@parity/truapi-provider": minor
---

Forward all light-client `chainHead_v1_*` requests to smoldot before provider readiness. Start a follow before sync and use the same subscription for pinned-block operations and unfollow. A follow acknowledgement does not signal readiness. Ordinary state requests still wait for sync.
