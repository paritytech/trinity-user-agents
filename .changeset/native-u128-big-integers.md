---
"@parity/truapi-host": major
---

Native hosts get `u128` amounts as numbers: `BigUInt` in the Swift bindings and `java.math.BigInteger` in the Kotlin ones. `TrUAPIHost` depends on `attaswift/BigInt` for it.
