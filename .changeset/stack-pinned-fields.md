---
"@parity/truapi-host": major
"@parity/truapi": minor
---

A build that sets `reservedValues.allowed` pins its stack to the descriptor it bundles. The core refuses a fetched copy
that gives a chain role a different genesis hash, adds or drops a chain role, or changes `assets`, `contracts`, `dotns`
or `coinage`. It keeps the copy it holds and reports `lastRefresh` as `refused`. A signed copy like that can mean a
stolen key, and the core logs a warning once for each one. A stored copy that changes one of those fields is ignored.

Breaking: a host that sets `allowed` no longer follows an operator who wipes the stack's chains, redeploys its
contracts or changes its assets. Each of those needs a new build that bundles the new descriptor. Set `allowed` only
on a stack that names a reserved value, as dotli does for pcf-devnet.

Breaking for the `truapi-host` CLI: a `--stack` that names Polkadot's genesis hashes or the `dot` TLD, such as a fork
of Polkadot, runs only with the new `--allow-reserved-values`. The core then pins it to the first copy the CLI fetched.
Among the built-in networks only pcf-devnet allows reserved values, and paseo-next-v2 and previewnet still follow a
wipe.

On a pinned stack the core also keeps the bundled relay `lightSpec` when it takes a newer copy. A host should open its
light client from the bundled descriptor, because `StackStatus.descriptor` carries no signature.

`truapi-host stack bundle --skip-same-projection` also writes a published copy that changes only a pinned field. It
compares the pinned fields on every stack, since any build may allow its stack reserved values.
