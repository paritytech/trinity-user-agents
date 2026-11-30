---
"@parity/truapi-host": major
"@parity/truapi": patch
---

A build that sets `reservedValues.allowed` pins its stack to the descriptor it bundles. The core refuses a fetched copy
that gives a chain role another genesis hash, adds or drops a chain role, or changes `assets`, `contracts`, `dotns` or
`coinage`. `lastRefresh` is then `refused` and the core keeps the copy it holds. A stored copy that changes one of
those fields is ignored, and the core starts from the bundled copy.

Breaking: a host that sets `allowed` no longer follows an operator who wipes the stack's chains, redeploys its
contracts or changes its assets. It needs a new build that bundles the new descriptor each time. dotli sets it for
pcf-devnet.

The core also keeps the bundled relay `lightSpec` when it takes a newer copy. A host opens its light client from the
bundled descriptor, since `StackStatus.descriptor` carries no signature.

`truapi-host stack bundle --skip-same-projection` also compares the pinned fields, whether or not the stack's build
allows reserved values, so a published copy that changes only one of them is still written.
