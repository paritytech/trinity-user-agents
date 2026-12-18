---
"@parity/truapi-host": patch
---

A `StackMismatch` in the Swift and Kotlin bindings prints the core's own description of the mismatch, such as `the relay chain gave genesis hash 0x…, not 0x…`, through `description` in Swift and `toString()` in Kotlin. A native host can log or show a mismatch without formatting each variant itself, and the text stays the one the core writes to its own log.
