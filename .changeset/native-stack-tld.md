---
"@parity/truapi-host": minor
---

The native `Stack` gives the stack's dotNS TLD as `tld()` in Swift and Kotlin. A host reads it from the bundled stack
before the runtime starts, as it reads share hosts and trusted products, and can take it as the TLD of every runtime
built on that stack, because the core refuses any later copy of the stack that changes it. Web hosts are unchanged.
