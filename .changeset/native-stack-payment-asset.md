---
"@parity/truapi-host": major
"@parity/truapi": minor
---

Native hosts get the stack's payment asset. `StackServices.paymentAsset` names it, or is `nil` when the stack has none
the core can use. The id an app keeps the asset under on the chain that runs Coinage comes from the build config's new
optional `paymentAssetIds`, which maps a chain's role to an `assetId`. Parity's configs in `stacks/` list People, and
`truapi-host stack verify --config` refuses a config whose `paymentAssetIds` names a role the stack has no chain for or
leaves the core no payment asset to give.

`StackServices.chainFacts(databaseDirectory:bundled:)` gives what the core knows of the stack's chains from the chains
themselves, by the chain's role: the asset's symbol, decimals, pallet and id on the chain that runs Coinage, once the
core has read its metadata on the chain that issues it. It throws when the core's database does not open. The core keeps
the asset's values only when its symbol is 1 to 50 bytes long and it has at most 38 decimals. When the values change,
the stack callbacks get `chainFactsChanged()`, which `StackHostBridge` gives an empty default. `NativeStackCallbacks`
requires it, so a Kotlin host that implements that interface has to add it.

When a new copy of the stack changes only the payment asset, a host that passed `launchServices` gets `restartRequired`.
If the stack is allowed reserved values, the core refuses that copy instead.
