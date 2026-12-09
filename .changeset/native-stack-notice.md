---
"@parity/truapi-host": minor
---

Native hosts can ask the core which states of the stack to show the user. `StackStatus` has a `notices()` method in
Swift and Kotlin that lists the states the status reports, most serious first, and returns an empty list when nothing
needs the user. There are five: a stack that has shut down, a newer copy of the descriptor that the core runs from its
next start, chains out of service because they answered with another genesis hash, a People chain whose
`NetworkSuffix` differs from the stack's TLD, and a stale copy. A host that shows one notice at a time takes the head
of the list, skipping any state it leaves out. The notice for chains out of service names them as users know them,
such as Asset Hub and People Chain, so a host needs no table of chain roles. Web hosts are unchanged.
