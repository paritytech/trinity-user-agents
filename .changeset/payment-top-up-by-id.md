---
"@parity/truapi": minor
"@parity/truapi-host": minor
---

Serve v0.2 `payment.top_up` and `payment.top_up_status_subscribe`: a top-up started under a caller-chosen id returns once accepted, the wallet claims its coins in the background, and the id is followed to `Claimed`, `ClaimedPartially` or `NotClaimed`. A v0.1 top-up still blocks until the claim ends.
