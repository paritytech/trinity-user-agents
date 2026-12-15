---
"@parity/truapi": minor
---

At protocol v0.3, each failed item of an NFT purse operation's `Incomplete` status carries why it failed: `MovedByOtherParty`, `TimedOut`, `Unfunded`, `MovesExhausted` or `Other`. A product tells an item the other side of a cheque took from one that never arrived without waiting for a timeout. A v0.1 or v0.2 product still gets the failed items' keys alone.
