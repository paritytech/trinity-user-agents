---
"@parity/truapi-host": major
"@parity/truapi": minor
---

Native hosts get the stack's chains along with their launch services. `StackServices` has `chains`, one `HostChain`
for each chain of the copy a runtime starts from, and `hopNodes`, the stack's HOP nodes. A `HostChain` carries the
chain's role, the id the host keeps it under, its genesis hash, its RPC endpoints and a cache key. The id comes from
the build config's `chainIds` for that role, or else is the stack's id and the role joined by `/`.

`StackServices.chainConfig(config)` takes an app's `chains_v2` chain config as JSON and returns it with the stack's
chains written in. Each stack chain takes the `uniform` node selection strategy, so each app on a stack starts at a
random one of a chain's endpoints and the apps spread over them. Chains outside the stack stay as they are.
`staleChainCaches(chains, record)` names the chains whose cached data a host drops, because their cache key moved or
the host has no key for them, and gives the record to store once it has. `BundledStack.chainId(role)` gives the id of
a role's chain without reading the launch services.

A native host that passed `launchServices` gets `restartRequired` once the core stores a copy whose chains differ from
the ones the host launched with. That includes a copy the core itself runs at once, such as one that only moves a
chain's endpoints. `truapi-host stack bundle --skip-same-projection` rewrites the bundled copy when a published copy
moves any chain's endpoints, the relay's included, or the HOP nodes, so a fresh install launches with the ones the stack
serves.
