---
"@parity/truapi": major
"@parity/truapi-host": major
---

At protocol v0.3, each failed item of an NFT purse operation's `Incomplete` status carries why it failed: `MovedByOtherParty`, `TimedOut`, `Unfunded`, `MovesExhausted` or `Other`. A product reads `MovedByOtherParty` to learn that the other side of a cheque took the item, without waiting for a timeout. `Incomplete.failed` holds `{ key, reason }` items in the v0.3 types, so code that reads it as keys has to change. A v0.1 or v0.2 product still receives the keys alone.
