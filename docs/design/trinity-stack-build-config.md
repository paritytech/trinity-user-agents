---
title: "Trinity stack build config"
type: design
status: draft
author: Mikelle
created: 2026-11-18
pr: 2200
---

# Trinity stack build config

## Problem

Right now each host decides in code which stack it runs. Every build carries the descriptors of three stacks, and the
code picks one. iOS picks by compiler flags, Android by the `TestnetEnvironment` its build type sets, and dotli by the
network the person selects. If the Polkadot Community Foundation (PCF) or anyone else wants to ship a different stack,
they have to change that code.

The mobile apps take their descriptors from `stacks/` in this repository, where a daily refresh job updates them through
a pull request. dotli keeps its own copies in `packages/config/.trinity/`, and its deployment sets
`VITE_NETWORKS` to say which of them the page offers.

```mermaid
flowchart LR
  S1["stacks/ in this repository<br/>committed descriptor copies<br/>refreshed daily through a pull request"]
  B1["iOS and Android build<br/>copies three stacks into the app"]
  C1["code picks one per build<br/>iOS: compiler flags<br/>Android: TestnetEnvironment"]
  S2[".trinity/ in dotli<br/>committed descriptor copies<br/>updated with trinity-stack update"]
  B2["dotli build<br/>bundles three stacks"]
  C2["loadStack.ts loads the selected one<br/>from the networks in VITE_NETWORKS<br/>and sets reserved values from a table"]
  K["core"]
  S1 --> B1 --> C1 --> K
  S2 --> B2 --> C2 --> K
```

[RFC 2](https://github.com/paritytech/trinity-user-agents/blob/main/docs/rfcs/trinity-stack-hosts.md), "Hosts load
stacks from descriptors", moves this choice out of host code. Each build ships its stack's pointer, a copy of the
stack's descriptor, and whether the stack may use reserved values, such as Polkadot's genesis hashes and the `dot` TLD.
RFC 2 does not give these a file format, and [#1899](https://github.com/paritytech/trinity-user-agents/issues/1899)
needs one.

## Proposal

A build config is a small JSON file that names one stack by its link, which holds the descriptor's URL and, for a signed
stack, the publisher's key. A build has one config for each stack it offers. Every mobile build offers one stack, and
some dotli deployments offer several.

```mermaid
flowchart LR
  URL["publisher's URL<br/>signed descriptor"]
  R["refresh, daily<br/>downloads and verifies"]
  PR["pull request<br/>CI checks every config"]
  C["committed copy<br/>next to the config"]
  CFG["build config<br/>one stack: name, link, policy"]
  B["app build<br/>copies both files"]
  A["app<br/>passes both files"]
  K["core<br/>reads the config"]
  URL --> R --> PR --> C --> B
  CFG --> B
  B --> A --> K
```

The design has five parts:

- A config is a JSON file with the stack's name, its link, its reserved-values policy and, optionally, whether the
  build accepts imported stacks and the ids the build's apps keep its chains under.
- The refresh commits each descriptor copy, and an app build downloads nothing.
- Each build system has one setting that holds the path to a config.
- A host copies the config and its descriptor into the app and passes their bytes to the core, which reads the config.
- `truapi-host stack verify --config` checks a config against its descriptor. The refresh and every pipeline that ships
  a build to users run it.

## The format

```json
{
  "$v": 1,
  "name": "paseo-next-v2",
  "link": "polkadotapp://stack?key=0x2b89d8ca74aa2e11ab55f5af1168cd6929b88d1998aecd979b42cfc1078d5377&url=https%3A%2F%2Fstack-paseo-next.parity-testnet.parity.io%2F.well-known%2Ftrinity-stack.json",
  "reservedValues": {
    "allowed": false,
    "extraGenesisHashes": [],
    "extraTlds": []
  },
  "imports": true,
  "chainIds": {
    "Relay": "nightly-relay",
    "AssetHub": "nightly-ah",
    "People": "nightly-people",
    "Bulletin": "nightly-bulletin"
  },
  "paymentAssetIds": {
    "People": 1
  }
}
```

- `name` matches `[a-z0-9][a-z0-9-]*` and names the descriptor copy, `<name>.json`, in the config's directory. It need
  not equal the descriptor's `id`.
- `link` is what RFC 2 calls the stack's pointer. It must carry the key when `allowed` is true. Any other config may
  name an unsigned stack, such as a local previewnet-engine network.
- `reservedValues` has the fields of the core's `ReservedValuesPolicy`, and only `allowed` is required.
- `extraGenesisHashes` and `extraTlds` name more genesis hashes and TLDs that the build's stack may not use. The core
  refuses them together with `allowed: true`.
- `imports` is optional and false when absent. It says whether the build can run a stack that a person imports from a
  link, as [RFC 3](../rfcs/trinity-stack-multiple.md) describes. A link to the build's own stack works in every build,
  whatever `imports` says. An imported stack may not name reserved values. Its chains get their own ids, because
  `chainIds` names the build's chains.
  [RUNTIME.md](../../rust/crates/truapi/RUNTIME.md#imported-stacks) has the import rules.
- `chainIds` is optional and maps a chain's role in the descriptor to the id the build's apps use for that chain in
  their stored data. A native host gets the chain under that id whichever copy of the descriptor the
  core runs. A chain whose role the map leaves out gets the stack's id and its role joined by `/`. The core refuses a
  config that gives two roles the same id, since the apps would then keep two chains under one id.
- `paymentAssetIds` is optional and maps a chain's role to the `assetId` the build's apps keep the stack's payment asset
  under on that chain. The core gives a native host the asset only when the map lists the chain that runs Coinage, and
  it reads no other role. `assetId` 0 is the chain's native token, so the core refuses a map that gives it to the
  payment asset. An imported stack's payment asset gets the same `assetId`. The two do not mix, because their chains
  have different ids. An iOS or Android build that
  sets the map can only import a stack with a payment asset.
- The core refuses a config with an unknown field or a `$v` other than 1. It reads `$v` first, so a config in a newer
  format gets a version error instead of an unknown-field error.

A stack allowed reserved values is pinned to its bundled copy: a newer copy may not change the fields that the doc
comment on `ReservedValuesPolicy` lists, such as the genesis hashes. Every stack's TLD is pinned too. The core takes
these fields from the bundled descriptor, so the config does not list them.

## Where the descriptor comes from

The descriptor is a separate file, `<name>.json`, in the same directory as the config and committed like it.

We read RFC 2's build step, which fetches, verifies and bundles a descriptor, as the refresh. The refresh runs
`scripts/update-stacks.sh`, which calls `truapi-host stack bundle` for every signed stack in
`rust/crates/trinity-stack/known-stacks.json`, the list of known stacks' names and links. An app build takes the copy
in the tree and downloads nothing.

A pull request shows a descriptor copy as one line of base64, so the refresh puts a decoded diff of each copy it
changed in its pull request's body.

## Selecting a config

The builds listed in [#1899](https://github.com/paritytech/trinity-user-agents/issues/1899) would have these configs:

| Build               | Config                    | `name`          | `reservedValues.allowed` | `imports` |
| ------------------- | ------------------------- | --------------- | ------------------------ | --------- |
| Parity nightly      | `nightly.build.json`      | `paseo-next-v2` | `false`                  | `true`    |
| Parity preview      | `preview.build.json`      | `previewnet`    | `false`                  | `true`    |
| Parity release      | `release.build.json`      | `polkadot`      | `true`                   | `false`   |
| Parity mainnet fork | `mainnet-fork.build.json` | `polkadot-test` | `true`                   | `false`   |
| PCF production      | `production.build.json`   | `polkadot`      | `true`                   | `false`   |

Parity's configs live in `stacks/` next to the descriptor copies. Each names a signed stack from `known-stacks.json`
with the link it has there. The Release config gives the reserved-values permission to the key PCF signs `polkadot`
with.

In `.github/CODEOWNERS`, the testnet copies, `paseo-next-v2.json` and `previewnet.json`, and their files in
`chain-facts/` can be approved without `@paritytech/host-sdk-team` or `@paritytech/hosts-team`. Every other file in `stacks/` needs one of the two teams. That
includes the configs and every copy the core pins a stack to, such as `polkadot.json`.

The mainnet-fork build is Safetynet ([#2424](https://github.com/paritytech/trinity-user-agents/issues/2424)). Its stack,
polkadot-test, is a Polkadot fork that the PreviewNet Engine publishes at `polkadot-test.substrate.dev`. We add its
config once [#2442](https://github.com/paritytech/trinity-user-agents/pull/2442) adds polkadot-test to
`known-stacks.json`, and until then Safetynet uses the nightly config, so it accepts imported stacks.

The setting and its default config in each build system:

| Build system | Setting                                               | Default                                                           |
| ------------ | ----------------------------------------------------- | ----------------------------------------------------------------- |
| Xcode        | build setting `TRINITY_STACK_BUILD_CONFIG`            | Debug, DevCI: preview. Nightly, Safetynet: nightly. Release: none |
| Gradle       | Gradle property `truapi.stackBuildConfig.<buildType>` | debug: preview. nightly, safetynet: nightly. release: none        |
| Web          | environment variable `TRINITY_STACK_BUILD_CONFIG`     | none                                                              |

Release has no default, so a release build with an empty setting fails. The release TestFlight builds and Android's
release unit tests in CI set it to `stacks/release.build.json`.

On Android the config selects only the core's stack. Other parts of the app choose their chains per Gradle build type,
in files such as `KnownChains.kt`, so a build's config has to name the same stack as those files, as the defaults do.
Nothing checks this. The requirement goes away once those files take their chains by role from the stack the core runs,
which is a task in [#1904](https://github.com/paritytech/trinity-user-agents/issues/1904).

The iOS app takes its chains from the same stack as the core. `KnownChains.swift` still has the ids its assets are
listed under for each Xcode configuration, and `TrUAPIBundledStackTests` checks them against the config's `chainIds`.

PCF keeps its own `production.build.json` outside this repository, with `polkadot.json` next to it, and passes its path
through the same setting. It refreshes `polkadot.json` in its own pipeline with `truapi-host stack bundle`. Whether that
refresh goes through a review is up to PCF.

## What each host does

The core takes the config and the descriptor as byte arrays in `BundledStack`, which a host passes in its runtime config
and to `Stack.openBundled`. `BundledStack` also holds the link of a stack the person imported. The core reads the config
with `BuildConfig` in `truapi` ([#2514](https://github.com/paritytech/trinity-user-agents/pull/2514)).

On iOS, the xcconfig files in `hosts/ios/Configs/` set `TRINITY_STACK_BUILD_CONFIG`, and a value passed on the
`xcodebuild` command line overrides them. The "Bundle Trinity stacks" build phase copies the selected config as
`stack.build.json` and its descriptor as `stack.json`, and the stack's `chain-facts/` file, if it has one, as
`stack.chain-facts.json`. `TrUAPIBundledStack` passes their bytes to the core. If
the core refuses the config, the app stops at launch, because the wallet derives its keys under the TLD it reads from
the bundled stack.

On Android, `:bindings:truapi-host` has one sync task per build type, which copies that build type's config and
descriptor into its `stacks/` assets under the same two names. `TrUAPIStack` passes their bytes to the core.

On the web, the page passes the two byte arrays in `ProductRuntimeConfig.stack`, with an imported stack's link in its
`imported` field. The core reads the config in the worker. A dotli deployment that offers one network has its bundler
read `TRINITY_STACK_BUILD_CONFIG` and import that config and its descriptor as bytes. dotli's descriptor copies are
committed in `.trinity/`, and someone refreshes them by hand with `npm run stacks:update`.

`ProductRuntimeConfig.stack` needs a config as well as a descriptor, so dotli cannot move to the `@parity/truapi-host`
release that takes a config until every network it offers has one. That includes each network of a deployment that
offers several, such as dotli.dev and dotli's Docker image. How such a deployment bundles its configs and lets the
person pick a network is up to dotli.

polkadot-desktop uses the same web runtime as dotli. Once it moves to a release that takes a config, it passes one in
`ProductRuntimeConfig.stack` the same way.

An app update can ship a different config while the device still stores a descriptor from the old one. For the build's
own stack the core handles three cases:

- If the key changed, the core never reads the old record, because it stores a stack's record under the publisher's key.
  It stores an unsigned stack's record under its URL, so changing that URL also starts a new record.
- If the stored copy breaks the new config's policy or changes a pinned field, the core ignores it and runs the bundled
  copy.
- If only a signed stack's URL changed, the core reads the stored record, starts from whichever of the stored and
  bundled copies has the higher `sequence`, and fetches from the new URL.

An app update does not touch an imported stack's link or stored copy, but it can change whether the stack runs:

- If the new config no longer sets `imports`, a start fails with `ImportsNotAccepted` and the host runs the bundled
  stack. The imported stack's storage stays until the host deletes it.
- If the new config names the stack the person imported, its link runs the bundled stack, on the bundled stack's
  storage. The storage the stack had as an import stays, and `storage_name` no longer gives its name. A native host that
  wants to delete it has to have kept that name.
- If the new config reserves a value the stored copy names, the stack can no longer start or be imported, and the host
  runs the bundled stack.
- If a native app now needs a service or payment asset the stored copy lacks, `launch_services` fails. The host imports
  the stack again to fetch a newer copy, or runs the bundled stack.

## Checking a config

`truapi-host stack verify --config <file>` takes a config in place of a stack. It reads the config and the descriptor
next to it and checks them together, without using the network:

- The core's reader accepts the config.
- The descriptor verifies under the key in the config's link, when the link carries one, and has not passed its
  `expiresAt`.
- The descriptor passes the config's policy, which the command checks with the core's own `Stack::bundled`.
- A config with `allowed: true` is refused if its descriptor names no reserved genesis hash or TLD.
- Each role in `chainIds` and `paymentAssetIds` names a chain of the descriptor. A `paymentAssetIds` that is set lists
  the chain that runs Coinage, so the core has an asset to give the app.
- The descriptor names every service a native app launches with: the DUB with a TURN service, an IPFS gateway, the
  dotNS content resolver and the Coinage instance. The command asks the core for the services a fresh install would
  launch with, and an app missing one of them stops at launch.

The refresh refuses an expired descriptor, but a copy can expire after the last refresh. Every pipeline that ships a
build to users runs `stack verify --config` on its config first, and fails on an expired copy or on a config the core
would refuse. In this repository that is the iOS Release pipeline, on `stacks/release.build.json`. The Android Release
app, PCF's production build and dotli's deployments need the same step in their own pipelines. A copy past
`validUntil` only gets a warning on the pipeline run. Such a copy still works in the app, and its publisher has nothing
newer for us to bundle.

A test in `truapi-host-cli` runs the same checks, except the one on `expiresAt`, on every `stacks/*.build.json` in each
pull request. It also checks each config's stack and link against `known-stacks.json`.

After it bundles a stack, `scripts/update-stacks.sh` runs `stack verify --config` on each config in `stacks/` that names
that stack, if the config passed the same check with the committed copy before the refresh. If the new copy fails one,
the script puts back the previous copy and its `stacks/light-specs/` file, and reports the stack as not refreshed, as it
does for a stack it cannot fetch.

For each config that passed, the script also runs `stack chain-facts --config`, which reads the stack's chains and
writes each one's native token and address prefix, and the payment asset's details, to `stacks/chain-facts/<name>.json`.
An app ships that file beside its descriptor copy and passes it to the core, which takes the address prefixes from it,
and the rest until it has read the chains. When a chain cannot be read, the previous file stays and the stack counts as
not refreshed.

The pull request then carries the other stacks, and the run goes red. The first
scheduled run after that pull request is merged or closed tries the stack again, so the stack comes in once its
publisher fixes it.

The refresh and the iOS Release pipeline run the released `truapi-host`. While that release has no `--config`, both skip
the check. The test in `truapi-host-cli` still checks a config the refresh skips, such as one whose committed copy is
past `expiresAt`, and fails on the refresh's pull request when the refreshed copy breaks it.

## Alternatives we rejected

- Each host could read the config itself, but then a config the CLI accepts could still fail in one of the apps.
- Every app build could download its descriptor, but then every build would need the `truapi-host` binary and network
  access, and a new descriptor would reach a release without a pull request.
- One config could hold several stacks, but in RFC 2 a build runs one stack at a time.
- The config could name only the stack and take the link from `known-stacks.json`. Then a config with `allowed: true`
  would not show whose key gets the permission, and a publisher outside this repository would first have to add its
  stack to Parity's list.
- dotli's `.trinity/stacks.json`, which `@parity/trinity-stack` writes with each stack's link, could take the policy
  too. That would change a format the package publishes for any project, host or not.
