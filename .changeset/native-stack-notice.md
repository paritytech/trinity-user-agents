---
"@parity/truapi-host": minor
---

Native hosts can ask the core which state of the stack to show the user. `StackStatus` has a `notice()` method in Swift
and Kotlin that gives back the most serious state the status reports, or nothing when none needs the user. From most
to least serious, the states are a stack that has shut down, a newer copy that runs from the next start, chains that
answered with another genesis hash and are out of service, a People chain whose `NetworkSuffix` differs from the
stack's TLD, and a stale copy. A host that shows one notice at a time takes it from there instead of ordering the
states itself. The notice for chains out of service names them as users know them, such as Asset Hub and People
Chain, so a host keeps no table of chain roles. Web hosts are unchanged.
