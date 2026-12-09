---
"@parity/truapi-host": minor
---

Native hosts can ask the core which state of the stack to show. `StackStatus` has a `notice(audience)` method in Swift
and Kotlin that gives the most serious state the audience sees, or nothing when none needs it. Testers see every state:
a stack that has shut down, a newer copy of the descriptor that the core runs from its next start, chains out of service
because they answered with another genesis hash, a People chain whose `NetworkSuffix` differs from the stack's TLD, and
a stale copy, in that order. Users of a release build see only the newer copy and the stale copy, since only the
stack's operator can change the rest. The notice for chains out of service names them as users know them, such as
Asset Hub and People Chain, so a host needs no table of chain roles. Web hosts are unchanged.
