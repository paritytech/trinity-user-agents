---
"@parity/truapi-host": major
"@parity/truapi": patch
---

A build that sets `reservedValues.allowed` pins its stack to the descriptor it bundles. The core refuses a fetched copy
that gives a chain role a different genesis hash, adds or drops a chain role, or changes `assets`, `contracts`, `dotns`
or `coinage`. It keeps the copy it holds, reports `lastRefresh` as `refused` and logs a warning, since a signed copy
like that can mean the stack's key was stolen. If a stored copy changes one of those fields, the core ignores it and
starts from the bundled copy.

Breaking: a host that sets `allowed` no longer follows an operator who wipes the stack's chains, redeploys its
contracts or changes its assets. Each of those needs a new build that bundles the new descriptor. dotli sets `allowed`
for pcf-devnet.

The core also keeps the bundled relay `lightSpec` when it takes a newer copy. A host should open its light client from
the bundled descriptor, because `StackStatus.descriptor` carries no signature.

`truapi-host stack bundle --skip-same-projection` also compares the pinned fields, whether or not the stack's build
allows reserved values, so it still writes a published copy that changes only one of them.
