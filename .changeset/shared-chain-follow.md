---
"@parity/truapi-host": patch
---

The core keeps one shared chain follow per connection for its own reads. Heads, transaction validation, the birth block of built extrinsics and reads of recent blocks now go through it, so they work on a light client and fit its two follow budget.
