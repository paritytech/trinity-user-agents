---
"@parity/truapi-host": minor
---

Native hosts get the stack's chains along with their launch services. `StackServices` has `chains`, one `HostChain`
for each chain of the copy a runtime starts from, and `hopNodes`, the stack's HOP nodes. A `HostChain` carries the
chain's role, the id the host keeps it under, its genesis hash, its RPC endpoints and a cache key. The relay, Asset
Hub, People and Bulletin chains of `polkadot`, `paseo-next-v2` and `previewnet` keep the ids Parity's apps already
store them under, such as `release-people`. Any other chain's id is its stack's id and its role joined by `/`.

`StackServices.chainConfig(config)` takes an app's `chains_v2` chain config as JSON and gives it back with the stack's
chains written in. Each stack chain's entry takes its genesis hash, nodes and relay from the stack, and only the
Bulletin chain's entry keeps `externalApi.hop`, set to the stack's HOP nodes. An entry that names a stack chain by
genesis hash under another id is left out when the config also lists that chain under its own id. Otherwise it stays
as the config has it, so a build that runs a stack without the kept ids still reaches its chains. A stack chain the
config has no entry for is not added. Chains outside the stack stay as they are.

A copy that only moves a chain's endpoints, or changes a chain other than the relay, Asset Hub, People and Bulletin,
still runs at once. Once it is stored, a native host that passed `launchServices` gets `restartRequired`, because its
own features keep the chains they launched with.
