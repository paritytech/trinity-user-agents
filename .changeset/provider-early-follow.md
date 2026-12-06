---
"@parity/truapi-provider": patch
---

Light-client `chainHead_v1_follow` and `chainHead_v1_unfollow` acknowledge subscriptions before the chain finishes syncing. Ordinary requests still wait and smoldot still owns follow events.
