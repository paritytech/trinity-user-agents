---
"@parity/truapi-host": minor
---

The raw host WASM exports `bulletinCidFromPreimageKey`, `encodeSs58Address`, and `decodeSs58Address`. Hosts can convert an exact Bulletin preimage digest and read or write checked SS58 account addresses with an explicit prefix without starting a runtime.
