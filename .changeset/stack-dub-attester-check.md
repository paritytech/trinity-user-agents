---
"@parity/truapi-host": minor
---

The core checks the stack's DUB. It asks the DUB for its attester through the host's fetch callback
(`fetchStackDescriptor` on the web, `NativeStackCallbacks` on native hosts) and reads that attester's
`PeopleLite.AttestationAllowance` on People. When People has no attestations left for it, as after a People wipe,
`StackStatus.mismatches` lists `dubAttester` and `StackNoticeTracker` shows testers the new `DubOutOfService` notice.
A DUB or People that can't be reached changes nothing.

A native host claims usernames before it builds a runtime, so it can check the DUB first with
`check_stack_dub_for_claim` (`BundledStack.checkDubForClaim` in Swift). It returns the attester to claim with, or a
`DubCheckError`: `OutOfService`, `Unreachable`, or `RestartRequired` when the next start would use another DUB or
People chain.
