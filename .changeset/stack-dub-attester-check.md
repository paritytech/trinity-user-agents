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
gets the request for the attester too. `StackNoticeTracker` shows the new `DubOutOfService` notice to testers only.
