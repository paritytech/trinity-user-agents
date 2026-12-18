---
"@parity/truapi-host": minor
"@parity/truapi": minor
---

Native hosts get each stack chain's address prefix in their chain config. The core reads the `System::SS58Prefix`
constant from each stack chain's runtime and keeps it in its database, and
`StackServices.chainConfig(config:databaseDirectory:)` writes it as the entry's `addressPrefix`. The app then shows
addresses in the format the chain declares, even when Remote Config lists another. Reading the prefix downloads the
chain's runtime metadata, so the core reads it only when it has none stored for the chain's current stack, generation and
genesis hash. A runtime upgrade that changes the prefix therefore takes effect only after the chain restarts from
genesis or the stack starts a new generation. A chain whose runtime
declares no prefix keeps the config's value. When a prefix the core keeps changes, the stack callbacks get
`chainConfigChanged()`.
