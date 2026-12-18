---
"@parity/truapi-host": minor
"@parity/truapi": minor
---

Native hosts get each stack chain's native token in their chain config. Once per launch, the core reads `tokenSymbol`
and `tokenDecimals` from the spec of each of the stack's chains and keeps them in its database.
`StackServices.chainConfig(config:databaseDirectory:)` writes them as the `symbol` and `precision` of the entry's asset
with `assetId` 0 and leaves the asset's name, icon and other fields as the config has them. An entry without that asset
gets none, and a chain whose spec names no token keeps the config's values. When a token the core keeps changes, the
stack callbacks get `chainConfigChanged()`. Once the core has read the tokens, a build whose Remote Config entries
describe another network shows the token of the chain it runs on. A token read under one generation of a stack is not
used for the next, so after a new generation the config's values apply until the core reads the token again. A build
config's `paymentAssetIds` may not give a chain `assetId` 0, since that is where the native token goes.
