---
"@parity/truapi": major
"@parity/truapi-host": major
---

The core reads transaction extension versions from each chain's metadata. It picks the newest V5 pipeline that lists
every extension a build supplies and can fill in the rest. A signed build that no V5 pipeline can carry goes out as V4,
and a build that no version can carry fails with `NoFitVersion`.

On the networks the hosts ship today this matches what iOS, Android and the `truapi-host` CLI configured: People and
Asset Hub on pipeline 1, Bulletin as V4. Web and Node hosts configured V4 for every chain, so their core builds on
People and Asset Hub now use pipeline 1.

A native host that builds its own transactions names their kind, a `HostTransaction` such as `PgasClaim` or `Coinage`,
and gets their version from `extrinsicVersionForHostTransaction`. The core keeps the extensions each kind carries and
whether it is signed, so a native host does not keep that list itself.

Breaking for hosts: the core no longer asks for extension versions, so a web or Node host drops `extrinsicVersion` from
its callbacks, and a Swift or Kotlin `HostBridge` drops `transactionExtensionVersions()`.
