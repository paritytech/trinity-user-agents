---
"@parity/truapi-host": minor
---

Native hosts can let the core decide what their stack banner shows. A host makes one `StackNoticeTracker` in Swift or
Kotlin, for users or for testers. It passes the tracker each `StackStatus` and each notice the user closes, and the
tracker answers whether to show a notice, hide the banner or leave it as it is. A closed notice stays hidden for as long
as the tracker lives. Testers see every state of the stack. Users see only a stale copy and a newer copy that waits for
the next start, since only the stack's operator can change the rest. Web hosts are unchanged.
