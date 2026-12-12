---
"@parity/truapi-host": minor
---

Native hosts get the stack's payment asset in their chain config. `StackServices.paymentAsset` names it: its issuing
chain, pallet and id from the stack, and the ids Parity's apps keep it under, 3 on the issuing chain such as Asset Hub
and 1 on the chain that runs Coinage such as People (65 on `previewnet`). It is `nil` when the stack names none, names
it on the Coinage chain, or lacks one of the two chains or the issuing chain's para id.

When a runtime starts, the core reads the asset's pallet index, symbol and decimals from the issuing chain, checks that
the Coinage chain holds a copy under the asset's XCM location, and reads whether each chain counts it as sufficient. It
keeps these facts in the core database, tries again every 30 seconds after a failure that may pass, such as a chain that
does not answer, and drops them when a chain says it does not hold the asset.

`StackServices.chainConfig(config:databaseDirectory:)` takes that database's directory. While the core keeps facts, it
writes the asset into both chains' entries: symbol, precision and sufficiency from the chains, `type` `statemine`, and
in `typeExtras` the pallet name and the asset's id, which on the Coinage chain is its location as hex. Other fields,
such as the icon and name, stay as the config has them. Without facts, the whole asset stays as the config has it. When
the stored facts change, the stack callbacks get `chainConfigChanged()`, which `StackHostBridge` gives an empty default.

On a stack not allowed reserved values, a copy that only changes the payment asset runs at once, as one that only
moves a chain's endpoints does. Once it is stored, a native host that passed `launchServices` gets `restartRequired`,
because the core reads and writes the asset its own features launched with. A stack allowed reserved values pins its
assets, so the core refuses such a copy.
