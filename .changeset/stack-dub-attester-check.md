---
"@parity/truapi-host": major
---

The core checks the stack's DUB. It asks the DUB for its attester through the host's fetch callback
(`fetchStackDescriptor` on the web, `NativeStackCallbacks` on native hosts), then reads that attester's
`PeopleLite.AttestationAllowance` on People. If the attester has no attestations left, for example after a People
wipe, `StackStatus.mismatches` lists `dubAttester` and `StackNoticeTracker` shows testers the new `DubOutOfService`
notice. Nothing changes if the core can't reach the DUB or People. `StackMismatch` has a new `dubAttester` case, so a
host that handles every case has to add it.

Native hosts can run the check before claiming a username, without a runtime, through `check_stack_dub_for_claim`
(`BundledStack.checkDubForClaim` in Swift). It returns the attester to claim with, or fails with a `DubCheckError`:
`OutOfService`, `Unreachable` or `RestartRequired`. `RestartRequired` means the next start would use another DUB or
People chain.
