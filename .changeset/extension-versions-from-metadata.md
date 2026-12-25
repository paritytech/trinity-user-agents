---
"@parity/truapi-host": major
---

The core picks a transaction's extension version from the chain's metadata. It takes the newest V5 pipeline that lists
every extension the transaction supplies and can fill in the rest. A signed transaction that no V5 pipeline can carry
goes out as V4, and one that no version can carry fails with `NoFitVersion`. On Polkadot, Paseo Next v2 and previewnet,
signed transactions use pipeline 1 on People and Asset Hub, and V4 on Bulletin.

A Swift or Kotlin host that builds its own transactions can ask the core for the version. It picks the kind of
transaction, a `HostTransaction` such as a PGAS claim, and passes the chain's metadata to its `extrinsicVersion` method.

Breaking: web and Node hosts remove `extrinsicVersion` from their callbacks. Swift and Kotlin hosts remove
`transactionExtensionVersions()` from their `HostBridge`. The types `ExtensionVersionMap` and `ChainExtensionVersion`
are gone on every host, and so is `ExtrinsicVersionHost` on web and Node.
