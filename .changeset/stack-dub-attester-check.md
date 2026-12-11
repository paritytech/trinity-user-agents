---
"@parity/truapi-host": minor
---

The core checks the stack's DUB. Once a host starts the refresh with its fetch callback, the core asks the DUB for its
attester through that callback and reads the attester's `PeopleLite.AttestationAllowance` entry on People. When People
holds no attestations for it, as after People is wiped and before the DUB is attested again, `StackStatus.mismatches`
lists it as `dubAttester` with the DUB's URL and the attester. The descriptor is then fetched every five minutes until
the DUB passes or a copy that names another DUB waits for the next start. Once the DUB passes, the core checks it again
every hour and on each `refreshStack()`. A DUB or People that cannot be reached changes nothing, and the core asks again
five minutes later. The fetch callback, `fetchStackDescriptor` on the web and `NativeStackCallbacks` on native hosts,
gets the request for the attester too. `StackNoticeTracker` shows the new `DubOutOfService` notice to testers only. A
native host claims usernames before it builds a runtime, so it can check the DUB first with `check_stack_dub_for_claim`
(`BundledStack.checkDubForClaim` in Swift). It returns the attester to claim with. People's answer counts only on a
chain the stack names as People. When People holds none, it fetches the descriptor, then fails with
`DubCheckError.RestartRequired` if the next start would use another DUB, or another People chain than the one that
answered, and otherwise with `DubCheckError.OutOfService`. It fails with `DubCheckError.Unreachable` when the DUB cannot
be asked, or with `RestartRequired` when a stored copy names another DUB.
