---
"@parity/truapi-host": major
"@parity/truapi": minor
---

Native hosts get the stack's payment asset in their chain config. `StackServices.paymentAsset` names it, or is `nil`
when the stack has none the core can use. The ids the asset is kept under in the chains' entries come from the build
config's new optional `paymentAssetIds`, which maps a chain's role to an `assetId`. Parity's configs in `stacks/` list
Asset Hub and People, and `truapi-host stack verify --config` refuses a config whose `paymentAssetIds` names a role the
stack has no chain for or leaves the core no payment asset to write.

`StackServices.chainConfig(config:databaseDirectory:)` takes the core database's directory. Once the core has read the
asset's symbol, decimals and sufficiency from the chains, it writes the asset into both chains' entries and leaves
fields such as the icon and name as the config has them. The core keeps the asset's values only when its symbol is 1 to
50 bytes long and it has at most 38 decimals. Otherwise it keeps none until the next launch, and both entries list the
asset as the config does. When the values it read change, the stack callbacks get `chainConfigChanged()`, which
`StackHostBridge` gives an empty default. `NativeStackCallbacks` requires it, so a Kotlin host that implements that
interface has to add it.

When a new copy of the stack changes only the payment asset, a host that passed `launchServices` gets
`restartRequired`. If the stack is allowed reserved values, the core refuses that copy instead.
