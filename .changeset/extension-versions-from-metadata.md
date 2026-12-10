---
"@parity/truapi": major
"@parity/truapi-host": major
---

The core reads transaction extension versions from each chain's metadata instead of asking the host. For each extrinsic
it builds, it picks the newest V5 pipeline that lists every extension the build supplies and can fill in the rest,
either with a well-known value or with the default of its type, such as `None` for an `Option`. A signed build that no
V5 pipeline can carry goes out as V4. If a runtime upgrade adds a pipeline the core cannot fill, builds stay on the
newest one it can. A build that no version can carry fails with `NoFitVersion`, which says what each version lacks.

On the networks the hosts ship today, iOS, Android and the `truapi-host` CLI get what they configured: People and Asset
Hub on pipeline 1, and Bulletin as V4 for a signed build. Web and Node hosts configured V4 for every chain, so their
core builds on People and Asset Hub now use pipeline 1, and Bulletin stays V4.

Breaking for hosts: the `transactionExtensionVersions` callback is removed, so a web or Node host drops
`extrinsicVersion` from its callbacks, a Swift or Kotlin `HostBridge` drops `transactionExtensionVersions()`, and a Rust
host drops its `ExtrinsicVersionHost` impl. `ExtrinsicService::over_chain`, `ExtrinsicService::from_provider` and
`EvmContractCaller::from_provider` no longer take a version host, `ExtrinsicServiceDeps` loses its `versions` field,
`ExtrinsicBuildError::HostVersions` is replaced by `NoFitVersion`, and the
`truapi.native.callback.transaction_extension_versions` marker is gone.
