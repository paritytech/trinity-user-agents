---
"@parity/truapi-host": minor
"@parity/truapi": minor
---

Native hosts get each stack chain's address prefix in their chain config. The core reads the `System::SS58Prefix`
constant from the runtime of each of the stack's chains and keeps it in its database, and
`StackServices.chainConfig(config:databaseDirectory:)` writes it as the entry's `addressPrefix`. The app then shows
addresses in the format the chain declares, even when Remote Config lists another. Reading the prefix downloads the
chain's runtime metadata, so the core reads it only while it keeps none for the chain's genesis hash. A runtime upgrade
that changes the prefix takes effect only after the chain restarts from genesis. A chain whose runtime declares no
prefix keeps the config's value.
`chainConfigChanged()` also fires when a prefix the core keeps changes.
