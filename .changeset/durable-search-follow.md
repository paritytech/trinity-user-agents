---
"@parity/truapi-host": patch
---

The search for a durable transaction reads each finalized block with `chainHead_v1_body` on the shared `chainHead_v1_follow` as the chain reports it, while the transaction is live.
