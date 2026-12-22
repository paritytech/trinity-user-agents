---
"@parity/truapi-host": minor
"@parity/truapi": minor
---

Native hosts get each stack chain's address prefix. The core reads the `System::SS58Prefix` constant from each stack
chain's runtime and keeps it in its database, and `StackServices.chainFacts(databaseDirectory:bundled:)` gives it as the chain's
`addressPrefix`, so an app can show addresses in the format the chain declares. It is `nil` for a chain whose runtime
declares no prefix. Reading the prefix downloads the chain's runtime metadata, so the core reads it only when it has none
stored for the chain's current stack, generation and genesis hash. A runtime upgrade that changes the prefix therefore
takes effect only after the chain restarts from genesis or the stack starts a new generation. When a prefix the core
keeps changes, the stack callbacks get `chainFactsChanged()`.
