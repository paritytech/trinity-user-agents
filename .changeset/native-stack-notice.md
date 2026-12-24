---
"@parity/truapi-host": minor
---

Native hosts can let the core decide what their stack banner shows. A host makes one `StackNoticeTracker` in Swift or
Kotlin for its audience, users or testers, and passes it each `StackStatus` and each notice the user closes. The tracker
answers with a `StackNoticeChange`: show a notice, hide the banner or leave it as it is. A notice the user closed stays
hidden for as long as the tracker lives. Testers see every state of the stack. Users see notices only for a stale copy
and for a newer copy that waits for the next start, because only the stack's operator can fix the others. Browser hosts
get no tracker. The core in every host, the browser's included, logs each status under `truapi.stack.status`, a marker
that `CORE_MARKERS` in `@parity/truapi-host/markers` keeps on the device.
