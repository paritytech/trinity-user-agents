---
"@parity/truapi-host": minor
---

The native `Stack` has a new method in Swift and Kotlin, `tld()`, which returns the stack's dotNS TLD without the
leading dot, such as `paseo`. A host can call it on the bundled stack before the runtime starts, for example to derive
the wallet's accounts. The core refuses any newer copy of the stack with a different TLD, so every runtime built on that
stack gets the same value. The browser host API doesn't change.
