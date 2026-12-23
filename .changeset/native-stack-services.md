---
"@parity/truapi-host": minor
"@parity/truapi": minor
---

Native hosts can take the services and contracts their own features use from the stack the core runs.
`BundledStack.launchServices(databaseDirectory)` in Swift and Kotlin gives the DUB, TURN and IPFS gateway URLs, the
dotNS contracts, the `AccountDataStore` contract and the Coinage instance of the copy a runtime on that directory starts
from. What that copy lacks, except the `AccountDataStore` contract, comes from the bundled copy. With no directory, or
one whose database does not open, everything comes from the bundled copy. The call fails when neither copy names a
service the host needs. A host reads them before it builds the runtime and passes them in as
`HostRuntimeConfig.launchServices`.

A newer copy that changes any of them runs from the next start, and `StackStatus` sets `restartRequired` once that copy
is stored. Web hosts get `restartRequired` for such a copy too. When the copy a runtime starts from gives other services
than the ones passed in, the runtime sets `restartRequired` from its first status.

`truapi-host stack verify --config` refuses a copy that lacks a service a native app launches with, since a fresh
install of that app would stop at launch. `truapi-host stack bundle --skip-same-projection` rewrites the bundled copy
when a published copy moves the TURN or IPFS gateway URL, as it does for the DUB.
