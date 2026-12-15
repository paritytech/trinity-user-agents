---
"@parity/truapi": patch
---

A deposit that loses to the sender's revoke ends as `Incomplete`, with the emptied keys in `failed`, about one block after the revoke lands, even before its first move is built. It used to wait out its one-hour limit. A cheque carries, with each item's secret, the revision the item's NFT had at its key, and cheques are now version 1. A host refuses a cheque of another version as corrupted.
