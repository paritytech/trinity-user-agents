---
"@parity/truapi-host": minor
---

Native hosts can take the services and contracts their own features use from the stack the core runs.
`BundledStack.launchServices(databaseDirectory)` in Swift and Kotlin gives the DUB, TURN and IPFS gateway URLs, the
dotNS content resolver and registry, the `AccountDataStore` contract and the Coinage instance of the copy a runtime
built on that directory starts from. What that copy lacks comes from the bundled copy, the DUB together with its TURN
issuer and the content resolver together with its registry. A host reads them before it builds the runtime. When the
database does not open, they come from the bundled copy. It fails when neither copy names one the host needs.

A newer copy that changes one of them runs from the next start, so the host's features always call the services of the
copy the core runs. `StackStatus` sets `restartRequired` once that copy is stored. A host that passes the services it
kept as `HostRuntimeConfig.launchServices` also gets `restartRequired` from the first status of a runtime whose copy
gives others, as when an earlier runtime in the same process stored a newer copy. Web hosts read no services, but they
get `restartRequired` for such a copy too.
