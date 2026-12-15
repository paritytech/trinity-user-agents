---
"@parity/truapi-host": minor
---

Native hosts get the stack's payment asset in their chain config. `StackServices.paymentAsset` names it, or is `nil`
when the stack has none the core can use. `StackServices.chainConfig(config:databaseDirectory:)` takes the core
database's directory. Once the core has read the asset's symbol, decimals and sufficiency from the chains, it writes
the asset into both chains' entries and leaves fields such as the icon and name as the config has them. When the values
it read change, the stack callbacks get `chainConfigChanged()`, which `StackHostBridge` gives an empty default.

When a new copy of the stack changes only the payment asset, a host that passed `launchServices` gets
`restartRequired`. If the stack is allowed reserved values, the core refuses that copy instead.
