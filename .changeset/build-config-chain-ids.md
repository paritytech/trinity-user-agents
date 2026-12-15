---
"@parity/truapi": minor
---

A host build config can carry an optional `chainIds`, which maps a chain's role in the descriptor to the id the build's
apps keep that chain under, such as `release-people`. Parity's configs in `stacks/` list the relay, Asset Hub, People
and Bulletin. `truapi-host stack verify --config` refuses a config whose `chainIds` names a role the stack has no chain
for, since that chain would lose the id its data is kept under, and one that gives two roles the same id.
