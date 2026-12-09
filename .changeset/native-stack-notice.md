---
"@parity/truapi-host": minor
---

Native hosts can let the core decide what their banner for the stack shows. A `StackNoticeTracker` in Swift and Kotlin,
made for users or testers, takes each `StackStatus` and answers whether to show a notice, hide the banner or keep it as
it is. It shows the most serious state its audience sees. Testers see every state: a stack that has shut down, a newer
copy of the descriptor that the core runs from its next start, chains out of service because they answered with
another genesis hash, a People chain whose `NetworkSuffix` differs from the stack's TLD, and a stale copy, in that
order. Users of a release build see only the newer copy and the stale copy, since only the stack's operator can change
the rest. When the user closes a notice, the tracker answers with the next state its audience sees, and the closed one
stays hidden for as long as the tracker lives. The notice for chains out of service names them as users know them,
such as Asset Hub and People Chain. Web hosts are unchanged.
