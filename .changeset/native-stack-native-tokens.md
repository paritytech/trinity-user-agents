---
"@parity/truapi-host": minor
"@parity/truapi": minor
---

Native hosts get each stack chain's native token. Once per launch, the core reads `tokenSymbol` and `tokenDecimals` from
the spec of each of the stack's chains and keeps them in its database. `StackServices.chainFacts(databaseDirectory:bundled:)`
gives them as each chain's `nativeToken`, which is `nil` for a chain whose spec names no token. When a token the core
keeps changes, the stack callbacks get `chainFactsChanged()`. A token read under one generation of a stack is not used
for the next, so after a new generation a chain has the one the build ships, if any, until the core reads it again. A
build config's `paymentAssetIds` may not give a chain `assetId` 0, since the apps keep the native token there.
