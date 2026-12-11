---
"@parity/truapi": major
"@parity/truapi-host": major
---

The core reads transaction extension versions from each chain's metadata and no longer asks the host for them. It picks
the newest V5 pipeline that lists every extension a build supplies and can fill in the rest, with a well-known value or
the default of its type. A signed build that no V5 pipeline can carry goes out as V4. A build that no version can carry
fails with `NoFitVersion`, which says what each version lacks.

On the networks the hosts ship today this matches what iOS, Android and the `truapi-host` CLI configured: People and
Asset Hub on pipeline 1, Bulletin as V4. Web and Node hosts configured V4 for every chain, so their core builds on
People and Asset Hub now use pipeline 1.

A native host that builds its own transactions asks `extrinsicVersionForMetadata` for their version, which follows the
same rule. It passes the chain's metadata, the extensions the transaction cannot go without, and whether transactions of
that kind are always, never or sometimes signed. Only always-signed ones can be V4, since a V4 transaction has no origin
but its signature. The iOS app does this and no longer reads the `transaction_extension_versions` Firebase key.

Breaking for hosts: the `transactionExtensionVersions` callback is removed, so a web or Node host drops
`extrinsicVersion` from its callbacks, a Swift or Kotlin `HostBridge` drops `transactionExtensionVersions()`, and a Rust
host drops its `ExtrinsicVersionHost` impl. `ExtrinsicService::over_chain`, `ExtrinsicService::from_provider` and
`EvmContractCaller::from_provider` no longer take a version host, `ExtrinsicServiceDeps` loses its `versions` field,
`ExtrinsicBuildError::HostVersions`, `UnknownPipeline` and `UnsignedV4` are replaced by `Version`, which carries an
`ExtrinsicVersionError`, and the `truapi.native.callback.transaction_extension_versions` marker is gone.
