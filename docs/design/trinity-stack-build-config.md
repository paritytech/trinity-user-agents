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
network the person selects. If PCF or anyone else wants to ship a different stack, they have to change that code.

The mobile apps take their descriptors from `stacks/` in this repository, where a daily job refreshes them through a
pull request. dotli keeps its own copies in `packages/config/.trinity/`, and its deployment sets `VITE_NETWORKS` to say
which of them the page offers.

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

[RFC 2](https://github.com/paritytech/trinity-user-agents/pull/1564) moves this choice into the build's configuration.
It says what the configuration holds (the stack's pointer, a bundled copy of its descriptor, and whether the stack may
use reserved values) but it does not say what the file looks like. This page proposes a format for
[#1899](https://github.com/paritytech/trinity-user-agents/issues/1899) and describes what each build system does with
it.

## Proposal

A build config is a small JSON file that names one stack. Each build points at one config. The build copies the config
and the committed copy of that stack's descriptor into the app, and the app passes the bytes of both to the core, which
reads the config itself.

Descriptor copies keep getting into the repository the way they do now: a scheduled job downloads each one, verifies it
and opens a pull request. A build only ships what is committed.

```mermaid
flowchart LR
  URL["publisher's URL<br/>signed descriptor"]
  R["daily refresh job<br/>downloads and verifies"]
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
  }
}
```

- `name` matches `[a-z0-9][a-z0-9-]*`. It is the file name of the descriptor copy, `<name>.json`, and does not have to
  equal the descriptor's `id`.
- `link` is the stack's link, which RFC 2 calls its pointer: the descriptor's URL and the publisher's key. The key is
  required, because RFC 2 says a built-in stack must be signed.
- `reservedValues` has the same fields as the core's `ReservedValuesPolicy`. Only `allowed` is required. RFC 2 lets a
  build add to the reserved values, which is what the two lists are for: they name more genesis hashes and TLDs that the
  build's stack may not use. They make no sense together with `allowed: true`, and the core refuses that combination.
- The core refuses a config with an unknown field, or with a `$v` other than 1. It reads `$v` first, so a config in a
  newer format is refused for its version.

For a stack that may use reserved values, RFC 2 says a refresh at run time must not change some fields, such as its
genesis hashes, TLD and contracts. The config does not list them, because the core takes them from the bundled
descriptor when it starts. The doc comment on `ReservedValuesPolicy` lists each field the core keeps.

The builds listed in [#1899](https://github.com/paritytech/trinity-user-agents/issues/1899) would have these configs:

| Build               | `name`          | `allowed` |
| ------------------- | --------------- | --------- |
| Parity nightly      | `paseo-next-v2` | `false`   |
| Parity preview      | `previewnet`    | `false`   |
| Parity release      | `polkadot`      | `true`    |
| Parity mainnet fork | `polkadot-test` | `true`    |
| PCF production      | `polkadot`      | `true`    |

Parity's Release build runs `polkadot` today, so its config gives the reserved-values permission to PCF's key, as the
code does now.

The links for paseo-next-v2, previewnet and polkadot are in `rust/crates/trinity-stack/known-stacks.json`, the list of
stack names and links that the `trinity-stack` crate ships. That list also has `pcf-devnet`, which the CLI bundles and
no config here names.

polkadot-test runs at `polkadot-test.substrate.dev`. It is a fork of Polkadot that the PreviewNet Engine deploys, and
the engine publishes a signed descriptor for it there. Parity's mainnet-fork build is the Safetynet build
([#2424](https://github.com/paritytech/trinity-user-agents/issues/2424)), and
[#2442](https://github.com/paritytech/trinity-user-agents/pull/2442) adds polkadot-test to `known-stacks.json` and
bundles it in both apps. We add the mainnet-fork config once #2442 is merged.

## Where the descriptor comes from

The descriptor is a separate file, `<name>.json`, in the same directory as the config and committed like it.

RFC 2 says the build step fetches the descriptor, verifies it and bundles the copy, as `truapi-host stack bundle` does.
It also says the step never lowers `sequence` below the copy it replaces.

We read that step as the scheduled refresh that writes the committed copy. If the step replaces a copy, that copy has to
be kept from one run to the next, and the command's own help says it writes the copy a host build ships. It is also how
the command is used today: `scripts/update-stacks.sh` runs it for every signed stack in `known-stacks.json`, and a daily
workflow puts the result into a pull request. An app build then takes the copy that is in the tree and downloads
nothing.

With this reading, an app build needs no network and no `truapi-host` binary, so it still works when a descriptor's
server is down. A new descriptor also reaches a release only through a pull request, where CI can check it before it is
merged.

There are two downsides. One is that the pull request shows a descriptor copy as one line of base64, so whoever approves
it cannot see what changed inside. On a stack allowed reserved values the core pins the stack to its bundled copy, so
new contracts in that copy become the next build's pins without anyone seeing them. The refresh would put a decoded diff
of each copy it changed in its pull request's body, and CODEOWNERS would ask one of the teams to approve a copy the core
pins a stack to.

The other is that the app build itself does not check `expiresAt`. The refresh refuses an expired descriptor, and the
core reports a stack as expired when it starts from one, but a copy that expires after the last refresh still gets
bundled. RFC 2 has the step refuse an expired copy when it fetches one, which the refresh does, and says nothing about a
copy that expires afterwards. So every pipeline that ships a build to users would check the copy with
`stack verify --config` before it builds.

During the build, each mobile host copies the config as `stack.build.json` and the descriptor it names as `stack.json`,
into the place where it keeps its stack files today. Only the build step reads `name`, to find the descriptor. The app
reads two files with fixed names and passes their bytes to the core.

## Selecting a config

Parity's configs would live in `stacks/` next to the descriptor copies: `nightly.build.json`, `preview.build.json`,
`release.build.json` and later `mainnet-fork.build.json`. Every config there has to name a signed stack from
`known-stacks.json`, because the refresh takes its links from that list and would never update the copy of any other
stack.

Each build system gets one setting that holds the path to a config:

| Build system | Setting                                                          | Defaults                                                          |
| ------------ | ---------------------------------------------------------------- | ----------------------------------------------------------------- |
| Xcode        | build setting `TRINITY_STACK_BUILD_CONFIG`                       | Debug, DevCI: preview. Nightly, Safetynet: nightly. Release: none |
| Gradle       | Gradle property `truapi.stackBuildConfig.<buildType>`            | debug: preview. nightly, safetynet: nightly. release: none        |
| Web          | env var `TRINITY_STACK_BUILD_CONFIG`, read by the bundler config | set per deployment                                                |

Debug, DevCI, Nightly and Safetynet keep the stacks they run now. Once #2442 moves Safetynet to polkadot-test, its
default becomes mainnet-fork.

Release has no default on purpose. Right now Release runs `polkadot` with reserved values allowed, and we don't want a
build to end up with that just because nobody set a config. So a release build with an empty setting fails.

Parity's own Release builds keep running `polkadot`. Their config is `stacks/release.build.json`, which names `polkadot`
with `allowed: true` and has the same link as `known-stacks.json`. The release TestFlight builds and Android's release
unit tests in CI pass that file's path in the setting. The Profile and Archive actions of the Xcode schemes build
Release too, so they fail until the person running them sets the path.

The config selects only the core's stack. Other parts of the mobile apps still choose their chains by build
configuration, iOS in `KnownChains.swift` and `SupportedAssets.swift` and Android in `KnownChains.kt`. A build's config
therefore has to name the stack its build configuration already runs, as the defaults above do. Nothing checks this. The
requirement goes away once those files take their chains by role from the stack the core runs, which is a task in
[#1903](https://github.com/paritytech/trinity-user-agents/issues/1903) and
[#1904](https://github.com/paritytech/trinity-user-agents/issues/1904).

PCF would not have to change any host code. It keeps its own `production.build.json` outside this repository, with
`polkadot.json` next to it, and passes the config's path through the same setting. It refreshes `polkadot.json` in its
own pipeline with `truapi-host stack bundle`, as `scripts/update-stacks.sh` does here. Whether that refresh goes through
a review is up to PCF.

## What changes in each host

The core reads the config, so a host does only what depends on its platform: it selects a config when it builds, copies
the config and its descriptor into the app, and passes the bytes of both to the core. `BundledStack`, which a host
passes in its runtime config and to `Stack.openBundled`, carries those two byte arrays as the build ships them, and the
core takes the link and the policy from the config. The core's reader is `BuildConfig` in `truapi`.

On iOS, the xcconfig files in `hosts/ios/Configs/` would set `TRINITY_STACK_BUILD_CONFIG`, and a value passed on the
`xcodebuild` command line overrides them. Today the "Bundle Trinity stacks" build phase copies the files of three
stacks. It would copy the selected config and its descriptor instead, reading the descriptor's file name from the config
with `plutil`. `TrUAPIBundledStack` would then read the two files and pass their bytes, so it no longer needs its switch
on `UNSTABLE`, `NIGHTLY` and `SAFETYNET`. If the core refuses the config, the app behaves the way it already does when
the stack resource is missing: everything that needs the core (products, Pocket cards, images loaded by CID) fails with
an error, and the rest of the app keeps running.

On Android, `:bindings:truapi-host` has one `syncStacks` task today, which copies three stacks into the assets of every
build type. It would get one task per build type, each copying that build type's config and descriptor into its
`stacks/` assets. `TrUAPIStack` would read the two files and pass their bytes, so it no longer has to map
`TestnetEnvironment` to a stack.

On the web, `@parity/truapi-host` runs in the browser and cannot read files, so the page passes the same two byte arrays
in `ProductRuntimeConfig.stack`, and the core reads the config in the worker. For a dotli deployment that offers one
network, the bundler would read `TRINITY_STACK_BUILD_CONFIG` and import that config and its descriptor as bytes. Today
dotli takes the link from `.trinity/stacks.json` and the reserved-values flag from a table in `loadStack.ts`. Both would
come from the config. dotli's descriptor copies are already committed in `.trinity/`, and someone refreshes them by hand
with `npm run stacks:update`.

`ProductRuntimeConfig.stack` takes nothing but those two byte arrays, so dotli cannot move to the `@parity/truapi-host`
release that takes a config until every network it offers has one, including each network of a deployment that offers
several, such as its Docker image. How such a deployment bundles its configs and lets the person pick a network is up to
dotli.

polkadot-desktop is not covered here, because [#1899](https://github.com/paritytech/trinity-user-agents/issues/1899)
only names iOS, Android and web.

An app update can ship a different config while the device still has a descriptor stored from the old one. The core
already handles the three cases:

- If the key changed, the stack id is different, so the old stored record is never read.
- If the stored copy breaks the new config's policy, or changes a field the new bundled copy pins, the core ignores the
  stored copy and runs the bundled one. Every stack pins its TLD. A stack allowed reserved values also pins each field
  that the doc comment on `ReservedValuesPolicy` says a newer copy may not change.
- If only the URL changed, the stored record is still read, because the stack id is the publisher's key and that did not
  change. The core starts from whichever of the stored and bundled copies has the higher `sequence`, and fetches from
  the new URL from then on.

## What changes in the CLI, scripts and tests

`truapi-host stack bundle` stays as it is. The refresh already uses it, and it needs nothing from the config.

`truapi-host stack verify` gets a `--config <file>` option, given in place of its stack argument. With it the command
reads the config and the descriptor next to it and checks them together, without using the network:

- The core's reader accepts the config: the name pattern, a link with a key, no unknown fields, and `$v`.
- The descriptor verifies under the key in the config's link and has not expired.
- The descriptor passes the config's policy. The command checks this with the core's own `Stack::bundled`, so it fails
  if, for example, a testnet descriptor starts naming a Polkadot genesis hash. Without this check the core would fail to
  start in the app.
- A config with `allowed: true` is refused if its descriptor does not name any reserved genesis hash or TLD, because
  that stack has no use for the permission. RFC 2 does not ask for this check.

The CLI and the apps read the config with the same code, so a config that passes `stack verify --config` is one every
app reads. In the app, the core checks the config, the signature and the policy when it starts, and does not start if
any of them fails.

Every pipeline that ships a build to users would run `stack verify --config` on that build's config before the build, so
the build fails on a config the core would refuse or on a copy that has expired since the last refresh. In this
repository that is the iOS Release pipeline, on `stacks/release.build.json`. The Android Release app, PCF's production
build and dotli's deployments are built elsewhere, so their pipelines need the same step. dotli's copies in `.trinity/`
are refreshed by hand, so they can be older than the ones in `stacks/`. A copy past `validUntil` still passes: the
command reports it as stale, and the pipeline would turn that into a warning on the run. We don't fail the build for it,
because such a copy still runs and a publisher that has not republished has nothing newer for us to bundle.

For the configs in `stacks/` we need a test in `truapi-host-cli` that runs the format, signature and policy checks on
every `stacks/*.build.json`. It leaves out `expiresAt`, because every pull request would otherwise fail on the day a
descriptor expires. The test also checks that each config names a signed stack from `known-stacks.json` and carries the
link that stack has there. A config repeats its stack's link, while the CLI's built-in networks and
`scripts/update-stacks.sh` take theirs from that list, so without the test the two could drift apart.

Besides that test, which runs on every pull request, the refresh would check each copy before it opens its pull request.
After it bundles a stack, `scripts/update-stacks.sh` runs `stack verify --config` on each config in `stacks/` that names
that stack. If the refreshed copy fails one, the script puts back the stack's previous copy and its
`stacks/light-specs/` file, and reports the stack as not refreshed, as it does for a stack it cannot fetch. The pull
request then carries the other stacks and the run goes red. The first scheduled run after that pull request is merged or
closed tries the stack again, so the stack comes in when its publisher fixes it. The refresh runs the released
`truapi-host`, so the script skips the check while that release has no `--config`, as it already does for the
`stack bundle` flags an older release lacks.

The hosts have tests of their own today. An iOS test starts the core on each of the three bundled stacks, and an Android
test checks each one's TLD and reserved-values flag. With one stack per build, each of those tests would cover the
config its build selected. Host tests run in Debug on iOS, and in Debug plus one module's release tests on Android, so
the other configs in `stacks/` are covered by the CLI test above. A config outside this repository is covered when its
publisher runs `stack verify --config`.

Three tests open a stack their build would no longer bundle. On iOS, `WebDeeplinkNormalizerTests` and
`PocketDeeplinkParserTests` open paseo-next-v2 in a Debug build. On Android, `DeeplinkWebHostNormalizerTest` opens all
three stacks from the synced assets. These tests would read their descriptors from `stacks/` as test resources.

`test_stack_copy_signatures` in the `trinity-stack` crate treats every `stacks/*.json` as a descriptor, so it has to
skip `*.build.json`. `scripts/write-refresh-changeset.sh` and the step in `update-stacks.yml` that defers refreshes of
light specs alone use the same glob and should skip them too, although the refresh never changes a config.
`scripts/update-stacks.sh` only reads the configs. It writes the `.link` and `.json` of each signed known stack and
deletes that pair for any other `.link` it finds, so it never writes a `*.build.json`.

In `.github/CODEOWNERS`, a rule for `/stacks/*.json` lets the refresh's copies be approved without either team. It also
matches two kinds of file that need one of the teams. One is the configs, where a build gets `allowed: true` and its
publisher key. The other is the copies the core pins a stack to: `polkadot.json` for the Release build, and
`pcf-devnet.json`, which the CLI runs with reserved values allowed. So that rule would become one line for each
testnet's copy, `paseo-next-v2.json` and `previewnet.json`. Every other file in `stacks/` falls under the rule for
`/stacks/`, including the configs and any copy added later, such as polkadot-test's.

## Alternatives we rejected

- Each host could read the config itself. Swift, Kotlin and TypeScript would then each decode the same format and refuse
  the same mistakes, and a config the CLI accepts could still fail in one of the apps.
- If every app build downloaded the descriptor, every build would need the `truapi-host` binary and network access, and
  a new descriptor would reach a release without going through a pull request.
- One config could hold several stacks. #1899 and RFC 2 speak of a build's stacks in the plural, but RFC 2 also says
  that each build still runs one stack, and every build in its table has one. Among the hosts covered here, the only
  ones that offer more are one development deployment of dotli and its Docker image. Those would take one config for
  each network they offer.
- The config could have only the stack's name, with the link taken from `known-stacks.json`. But the link carries the
  publisher's key. If the config only had a name, a config that says `allowed: true` would not show who gets that
  permission, and a publisher outside this repository would have to add its stack to Parity's list before it could
  build. With the link in the config, the permission and the key it applies to are reviewed together. The cost is that a
  known stack's link is written by hand in two places, `known-stacks.json` and the config, which is why the test above
  compares them.
- We could also extend `.trinity/stacks.json`, but `@parity/trinity-stack` defines that file's format and writes it for
  any project, host or not. Its values are plain link strings, so adding a policy would change a published format for
  readers that have no use for it.
