---
"@parity/truapi": patch
---

A `revokeCheque` that loses to the recipient's deposit ends as `Incomplete`, with the emptied keys in `failed`, about one block after the deposit lands. It used to take 30 minutes. When the revoke's own move was already submitted, the revoke ends once the deposit is finalized. A deposit whose move was already built and that a revoke beat ends the same way, instead of after an hour. A reorg can drop a deposit seen in a best block. The revoke then reports the key failed while its NFT is back at it, and revoking again moves it.
