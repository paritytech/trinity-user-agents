# Building, configuring & publishing

This guide explains how to configure the app, sign it, and distribute it to
**TestFlight** and **Firebase App Distribution**.

> This repository ships a **default CI/CD setup**: GitHub Actions workflows
> (`.github/workflows/`) driven by Fastlane lanes (`fastlane/`) — see §10. It is
> preconfigured for the upstream project, so a fork must supply its own secrets,
> `match` signing repo, and runners before it runs green. Sections 5–9 document
> the underlying Apple/Google tooling the pipeline automates, so you can also
> build, sign and distribute by hand or port the flow to another CI system
> (GitLab CI, Bitrise, Xcode Cloud, …).

---

## 1. How configuration works

Configuration comes from four places:

- **Brand identity** — bundle id, display name, deep-link scheme, universal-link
  domains, legal URLs — in `Configs/brand.xcconfig` (§4).
- **Build-time secrets** (Sentry DSN) — environment variables baked
  into the app by `generate_secrets.sh` (§2).
- **The Trinity stack** the build ships (§4), or a newer copy of it the core
  has fetched: the chains and their RPC nodes, the identity backend and its TURN issuer, the IPFS gateway, the
  DotNS contracts, the `AccountDataStore` contract and the Coinage instance.
- **Runtime configuration**, fetched at launch from Firebase Remote Config (§3):
  the chains' names and assets and the other settings listed there. Nothing in this group is
  bundled with the app: without a Firebase project serving these keys the app
  stays on its startup screen.

The build-time secrets are wired through three files:

| File | Committed? | Purpose |
|------|-----------|---------|
| `Runscripts/generate_secrets.sh` | ✅ yes | Generates the Swift below from `env-vars.sh` / the environment. |
| `polkadot-app/env-vars.sh` | ❌ gitignored | Your secrets. Created from `env-vars.template.sh`. |
| `polkadot-app/Generated/Secrets.generated.swift` | ❌ gitignored | Generated Swift (`enum GeneratedSecrets`) read by the app. Produced by `generate_secrets.sh`. |

Resolution order (highest priority first): **`env-vars.sh` → the process
environment**. Any value left unset becomes an empty string, which simply
disables the corresponding feature. The app therefore builds and runs with safe
public defaults even with no secrets configured.

The **"Generate Secrets"** Xcode build phase runs `generate_secrets.sh`
automatically on every build (it is skipped when `RUN_IN_CI=true` — see the CI
note below), so you rarely need to run it by hand.

### First-time local setup

```bash
./Runscripts/setup-secrets.sh
```

This scaffolds `env-vars.sh` and the `GoogleService-Info` plists from their
`*.template` files (without overwriting anything that already exists) and
generates `Secrets.generated.swift`. The app then builds; features that need a
real secret stay disabled until you provide one. Reaching the UI additionally
needs the Remote Config parameters from §3.

> **In CI:** set `RUN_IN_CI=true` (which skips the in-Xcode generation and the
> Google-plist copy), export the variables directly into the job environment
> from your secret store, and run `./Runscripts/generate_secrets.sh` before
> building. Provide the active `GoogleService-Info.plist` yourself.

---

## 2. Environment variables

### Secrets — set these in `polkadot-app/env-vars.sh` or the CI environment

| Variable | Used for | If empty |
|----------|----------|----------|
| `SENTRY_DSN` | Sentry crash/issue reporting DSN (ignored unless the build links Sentry — see §9) | Issue monitoring disabled |

### Signing & distribution — GitHub Actions secrets (not needed for local simulator runs)

These are the names the shipped pipeline reads (`.github/workflows/`,
`.github/actions/`). Unlike the table above, they **are** contracts: rename one
and the workflow that reads it fails.

Required for any signed build:

| Secret | Used for | Read by |
|--------|----------|---------|
| `ASC_KEY_ID` | App Store Connect API key ID | TestFlight upload, build-number lookup, device registration, signing refresh |
| `ASC_ISSUER_ID` | App Store Connect API issuer ID | same as above |
| `ASC_KEY_BASE64` | Base64-encoded `.p8` private key | same as above |
| `KEYCHAIN_PASSWORD` | Password for the temporary CI keychain | every signed build |
| `MATCH_PASSWORD` | Passphrase that decrypts the `match` assets | every signed build |
| `FASTLANE_RO_PAT` | Fine-grained PAT with read access to the `match` repo | every signed build |
| `FASTLANE_RW_PAT` | The same PAT with write access | `ios-update-signing-data.yml` only |
| `GOOGLE_SERVICE_INFO_DEV_BASE64` | Base64 development `GoogleService-Info.plist` | PR builds and tests |
| `GOOGLE_SERVICE_INFO_RELEASE_BASE64` | Base64 production `GoogleService-Info.plist` | release and nightly archives, nightly simulator build |
| `GOOGLE_SERVICE_INFO_SAFETY_BASE64` | Base64 Safetynet `GoogleService-Info.plist` (separate Firebase app for `…​.safety`) | Safetynet archives |

Required only by the distribution target you actually use:

| Secret | Used for | Read by |
|--------|----------|---------|
| `CREDENTIAL_FILE_CONTENT` | Google service-account JSON for App Distribution | `ios-firebase-debug-distribution.yml` |
| `FIREBASE_APP_ID` | Firebase App Distribution app ID (`1:…:ios:…`) | `ios-firebase-debug-distribution.yml` |
| `SENTRY_AUTH_TOKEN` | Uploading dSYMs to Sentry (the build phase skips when `sentry-cli` is unconfigured — see §9) | signed builds |

Optional — these gate reporting steps only, and a fork can leave them unset:

| Secret | Used for | Read by |
|--------|----------|---------|
| `NOTIFICATION_BOT_URL`, `NOTIFICATION_BOT_TOKEN` | The relay the announcements post through | `ios-nightly-distribution.yml`, `ios-release-distribution.yml` |
| `CI_MATRIX_ROOM_IDS` | Comma separated rooms to announce into. One message per room | `ios-nightly-distribution.yml`, `ios-release-distribution.yml` |
| `TESTFLIGHT_DISTRIBUTION_LINK` | One ready-to-render markdown link entry, e.g. `[TestFlight](https://testflight.apple.com/join/<id>)`. Kept in a secret so the access hint stays out of this public repository | `ios-nightly-distribution.yml`, `ios-release-distribution.yml` |

`SENTRY_DSN` from the first table is also stored as a
GitHub Actions secret, because CI runs `generate_secrets.sh` from
`.github/actions/configure-secrets` instead of reading `env-vars.sh`. The DSN is
stored as `SENTRY_DSN_IOS`, since the Android app reports to its own Sentry
project through `SENTRY_DSN_ANDROID`.

Tester groups are a workflow variable rather than a secret: `FIREBASE_GROUPS` is
set in `ios-firebase-debug-distribution.yml` (default `polkadotapp-ios`) and can be
overridden per run.

Backend and on-chain endpoints (identity backend, TURN issuer, IPFS gateway,
DotNS contracts) are not separate build-time variables: they come from the Trinity
stack the build ships (§4).

Keys the app no longer reads are listed in neither table. Retiring their entries in
the Firebase console is a separate operational step.

---

## 3. Firebase setup

The app uses Firebase for Remote Config. The real `GoogleService-Info.plist`
files are **not** committed.

1. Create a Firebase project and register two iOS apps — one for development
   (bundle id `…​.develop`) and one for production.
2. Download each `GoogleService-Info.plist` and save them as:
   - `polkadot-app/GoogleService/GoogleService-Info-Dev.plist`
   - `polkadot-app/GoogleService/GoogleService-Info-Release.plist`
   - `polkadot-app/GoogleService/GoogleService-Info-Safety.plist`
3. During a build, the **"Google info"** build phase copies the correct one to
   `polkadot-app/GoogleService-Info.plist` based on `$CONFIGURATION`
   (Debug/Dev/DevCI → Dev, Safetynet → Safety, Release/Nightly → Release). In CI
   (`RUN_IN_CI=true`) this copy is skipped — provide the active plist yourself.

`*.plist.template` files document the expected structure with placeholder values;
`setup-secrets.sh` copies them into the real filenames so a fresh checkout builds
with an inert Firebase configuration until you drop in real plists.

### Remote Config parameters

At launch the app fetches Remote Config (`FirebaseApplicationService`) and waits
for the chains below to come up before showing any UI. If the fetch fails or
`chains_v2` is missing, it stays on the startup screen with a "Configuring
application…" notice.

The chains and their RPC nodes, the identity backend and its TURN issuer, the IPFS
gateway, the DotNS contracts, the `AccountDataStore` contract and the Coinage instance come from the Trinity
stack the build ships (§4), or from a newer copy the core fetched and stored on an
earlier run. The app reads them once per launch, from whichever copy the core
starts from. When a newer copy changes one of them, the change takes effect at
the next launch, and the app asks the user to restart once the core has stored
that copy.

A service the copy lacks comes from the bundled copy, as
[`StackServices`](../../../rust/crates/truapi/src/stack/services.rs) describes.
When the core database does not open, the app takes all of them from the bundled
copy, and building the runtime then fails as well.

The identity backend is
[device-uniqueness-backend-community](https://github.com/paritytech/device-uniqueness-backend-community),
which is open source.

Required for the app to start:

| Parameter | Type | Value |
|-----------|------|-------|
| `chains_v2` | JSON array | The chain set. Decoded as `[RemoteChainModel]` (`Packages/ChainRegistry/Sources/ChainRegistry/Model/RemoteChain/`): each entry carries `chainId`, `name`, `addressPrefix`, `assets` (`assetId`, `symbol`, `precision`, …), `nodes` (`url`, `name`) and optional `genesisHash`, `options`, `explorers`, `types`, `additional`. The `chainId` values and asset indices are fixed by the build configuration — see below. The app lists the chains of the Trinity stack it launched on and no others. `genesisHash`, `nodes`, `nodeSelectionStrategy`, `parentId` and `externalApi` come from the stack, and only the Bulletin chain gets HOP nodes. Everything else, such as `name`, `icon`, `assets` and `options`, comes from the entry under the chain's id, except what the core gives. `addressPrefix` comes from the stack's file in `stacks/chain-facts/`, which the build ships. The `symbol` and `precision` of the native asset at index `0` and the payment asset, which "Chain ids per environment" below describes, come from the chains once the core has read them, and from that file until then. For a stack without such a file, `addressPrefix` stays the entry's, and so do the other values until the core has read the chains. For a stack chain with no entry, or with one the app cannot read, the app keeps what an earlier entry gave. If there was none, the chain has its role as its name, no assets, and address prefix 42 when there is no such file either. People and Asset Hub are the exceptions: the app does not list them until it has read an entry, so a new install stops at the setup error. |

Optional — an absent key disables or degrades the feature it drives:

| Parameter | Type | Used for |
|-----------|------|----------|
| `latest_ios_version` | string | Latest published app version; logged only. |
| `coinage_privacy_config` | JSON object | `{"balanced":{"ringFillPercent":20,"anonymityMinutes":10,"anonymityMembers":8},"maxPrivacy":{"ringFillPercent":90,"anonymityMinutes":10,"anonymityMembers":16}}` (the bundled defaults) — when a Balanced or Max privacy voucher becomes spendable (`CoinagePrivacyConfigStore`). `ringFillPercent` (0–100) releases it once the ring holds that share of its capacity; `0` releases it as soon as it lands in a ring. `anonymityMinutes` × `anonymityMembers` (both > 0) is the member-minutes budget of the slower route: ready once minutes since inclusion × (members − unloaded) reaches it, so 8 unclaimed members wait 10 min and 16 wait 5 min under the Balanced defaults. That route stays shut until the inclusion time and the ring's unloaded count have been read, which is where a restored install starts. Every field is optional: a missing or out-of-range field takes its own default, while a value of the wrong type (`7.5`, `"abc"`) drops the whole key to the defaults. A newly activated value applies at the next readiness evaluation, without a restart. Minimum privacy is not configurable. |
| `collectibles_enabled` | bool | Feature gate for the Collectibles card on the Pocket tab. The card opens the `stash` product on the network's dotNS suffix. |
| `materials_enabled` | bool | Remote switch for Materials on Pocket card faces. The core reads it each time it resolves Materials. `false` draws every Materials node Plain, and the core answers products that Materials are unsupported. Without the key Materials stay off. |
| `script_workers_enabled` | bool | Remote switch for the engine product workers run in. The app reads it from the core each time a worker starts. `true` runs each worker as a script inside the core, with QuickJS in a wasm sandbox. `false` or no key runs it in a headless web view. A worker that uses a web API the script engine does not provide fails to start under `true`. |
| `payment_asset_config` | JSON object | `{"symbol": "CASH", "iconSquareUrl": "https://…/square.svg", "iconWideUrl": "https://…/wide.svg"}` — the payment asset's symbol and logos: a square mark for amounts and payment messages, a wide mark-plus-wordmark for the balance card, as absolute web URLs (SVG or PNG; an SVG must not set `fill="none"` on its root element, which the iOS renderer cannot draw). Each field is optional; anything missing or failing to load falls back to the bundled brand (`BRAND_CASH_SYMBOL` and the built-in mark). Logos are fetched as soon as the config is applied and kept cached by URL, so a change shows on the next config refresh without an app update; publish a changed logo under a new URL. Test assets live in `docs/assets/payment-asset/`. |
| `app_sharing_url` | string | Download link included in the message the ID card's Share button composes ("Download it at {link} and add me – my username is {username}."). Without it the message is shared without the link sentence. |
| `app_update_minimum_build_ios`, `app_update_latest_build_ios`, `app_update_url_ios` | number, number, string | The update prompt. A build whose `CFBundleVersion` is below the minimum has to update before it can be used, and one below the latest is offered the update. "Update" opens the link, and without a web link the prompt has no "Update" button. Absent or `0` shows no prompt. Android reads keys of its own, so the values can differ per platform under one condition. |
| `funding_config` | JSON object | `{"providers": ["ramp.dot", …]}` — `providers` are the dotNS names of the funding providers the overlay offers; the host lists only these, and the core reads each one's manifest and Worker from dotNS. Names that are not product ids are skipped and logged; repeats count once. A config refresh relists them without a restart. Without it no published provider is offered (test builds still offer the providers they bundle). |

**How a value is read.** The Rust core declares every key in these tables
(`CoreRemoteConfig`) with one type: on/off, whole number or text. A JSON value
and a URL are text. `FirebaseApplicationService` hands the core the string
Firebase holds for each declared key when it starts and after each activation,
and the app reads every value back from the core. An on/off value counts only
when it is written exactly as `true` or `false`, and a number only when it is a
whole number. A value of the wrong type reads like an absent key: off, `0` or
empty text.

After the first successful sync, the app activates every update the Firebase
SDK fetches in real time. For example, changing only `materials_enabled`
updates the open debug list. A change to the minimum build reaches the
update prompt. The app also fetches at launch and on returning to the
foreground at least an hour after the last scheduled fetch.

**Remote Config on a device.** Debug, DevCI, nightly and safetynet builds have a
Remote Config screen in the debug menu, which a shake opens. It lists every key
the core declares, including the ones only Android reads, with the value in
effect. An on/off key has a switch, and a number or text key opens an editor.
Rust keeps the overrides in one host storage entry in UserDefaults. It restores
them before the first read, even when the runtime has not started. The row shows
the Firebase value under an override, and the editor can restore that value.
With search empty, **Clear all overrides** shows the override count and asks for
confirmation. Clearing restores Firebase values or defaults on this device.
A factory reset also clears saved and in-memory overrides.
`issue_proxy_api_key` shows as dots and its editor starts empty. The list
refreshes when the core reports a change to a key's Firebase value or override.
It keeps the search and any text in an open editor. Other screens that cache a
value keep it until they read it again. The debug screen also shows the Firebase
installation ID and the environment signal the build sends,
which Remote Config conditions match on.

**Chain ids per environment.** The app finds the People, Asset Hub and
Bulletin chains in `chains_v2` under the ids in its build config's `chainIds`.
`SupportedAssets` names each asset it expects by chain id and `assetId` index,
and takes those chain ids from `KnownChainId`
(`polkadot-app/AppConfig/KnownChains.swift`), which hardcodes them for each
environment compiler flag (§4 shows which configuration sets which flag). Your
chain set must use the same identifiers:

| Environment flag | People chain | Asset Hub | Bulletin |
|------------------|--------------|-----------|----------|
| `UNSTABLE` | `preview-people` | `preview-ah` | `preview-bulletin` |
| `NIGHTLY` | `nightly-people` | `nightly-ah` | `nightly-bulletin` |
| neither (release) | `release-people` | `release-ah` | `release-bulletin` |

The core takes these ids from the `chainIds` of the build config each environment ships:
`stacks/preview.build.json` under `UNSTABLE`, `stacks/nightly.build.json` under `NIGHTLY` and Parity's
`stacks/release.build.json` in release. The same configs name the relay chain `preview-relay`, `nightly-relay` and
`release-relay`. A chain the config does not list gets its stack id and role joined by `/`, such as
`<stack id>/People`. A fork that ships its own stack lists the same ids in its config's `chainIds` and
`paymentAssetIds`, so `KnownChainId` and `SupportedAssets` need no change.

Asset Hub entries must expose the native asset at index `0`, USDT at `1`, USDC at
`2`, the funded stable asset at `3` (not used in `UNSTABLE`) and PGAS at `4`; the
People chain exposes the native asset at `0` and the app's main asset at `1`
(`65` in `UNSTABLE`). People's main asset is the stack's payment asset, and the
core takes its id from the `paymentAssetIds` of the same build configs. The
asset's symbol, decimals, pallet and id on People, which the core gives as the
table above says, replace what the People entry says of it, and an entry without
the asset gets it. Its name, icon and `priceId` stay the entry's.

---

## 4. Build configurations

| Configuration | Bundle id | Environment flag | Environment |
|---------------|-----------|------------------|-------------|
| `Debug` / `DevCI` | `…​.develop` | `UNSTABLE` | Unstable preview backend |
| `Nightly` | production id | `NIGHTLY` | Stable testnet, full feature set — TestFlight internal testers |
| `Release` | production id | — | Mainnet — TestFlight internal testers |
| `Safetynet` | `…​.safety` | `NIGHTLY` | Nightly chains, Release feature set — the release build proven before release; separate app, installs alongside production |

Each configuration also ships the Trinity stack its build config names, through the `TRINITY_STACK_BUILD_CONFIG`
build setting: `stacks/preview.build.json` for Debug and DevCI, and `stacks/nightly.build.json` for Nightly and
Safetynet, as paths relative to the repository root. Release names none, so a Release build or archive fails until one
is passed. Parity's is `stacks/release.build.json`, and a fork passes its own. The TestFlight Release pipeline runs
`truapi-host stack verify --config stacks/release.build.json` before it builds, so a copy that expired after the last
refresh fails the run. When the installed `truapi-host` cannot check a build config, or is too old to know one of its
fields, the pipeline warns and builds without the check. A fork's pipeline needs the same step with its own config.

A build claims only the share domain the app reads links on, the host of the `web-gateway` of the stack it ships.
Debug, DevCI, Nightly and Safetynet claim that host, so on a Paseo build a `dot.li` link opens in the browser. Build
settings are fixed when the build starts, so no build phase can set the host. The build pre-action of each app scheme
reads it from the stack copy and writes it as `TRINITY_STACK_SHARE_HOST` to the gitignored
`Configs/stack.generated.xcconfig`. The "Bundle Trinity stacks" build phase fails when the stack names no
`web-gateway`, and when that file was written for another build config, which happens when a build skips the schemes'
pre-action. It also fails when the stack names no `dub`, `turn` or `ipfs-gateway` service, no DotNS `contentResolver`
or no Coinage instance, which the app cannot run without. Release claims only `dot.li`, so a fork whose Release stack
has another gateway adds that host to `polkadot-app/polkadotAppRelease.entitlements`.

Brand identity lives in `Configs/brand.xcconfig`, included by every
`Configs/base.*.xcconfig`. Change it to your own identifiers before signing or
distributing. The bundle id, App Group and keychain access group of every build
derive from it, and so does Release's `dot.li` universal-link domain. `Configs/brand.template.xcconfig`
documents the key contract:

| Key | Used for |
|-----|----------|
| `BRAND_DISPLAY_NAME` | App name; some configurations append a suffix (`Configs/base.*.xcconfig`) |
| `BRAND_BUNDLE_ROOT` | Bundle id root; per-configuration suffixes and the `NotificationServiceExtension` id derive from it |
| `BRAND_DEEPLINK` | Custom URL scheme base; per-configuration suffixes are appended |
| `BRAND_SHARE_ROOT` | Universal-link (`applinks:`) domain Release claims, host only, no scheme |
| `BRAND_CASH_SYMBOL`, `BRAND_FIAT_SYMBOL` | Currency symbols shown in the UI |
| `BRAND_TERMS_HOST`, `BRAND_PRIVACY_HOST` | Terms of use / privacy policy pages — host and path, no scheme |
| `BRAND_CONTACT_EMAIL` | Support contact shown in the app |

Every key must be present and non-empty: a missing one expands to an empty
string and the app traps at launch naming the key (`AppConfig.Brand`). Per-
configuration values (compiler flags, icon suffix, bundle suffix) stay in
`Configs/base.*.xcconfig`, `polkadot-app/Configs/*.xcconfig` and
`NotificationServiceExtension/Configs/*.xcconfig`.

---

## 5. Code signing

You need an Apple Developer account and a registered App ID for the app **and**
its `NotificationServiceExtension`.

Recommended: **App Store Connect API key** (`.p8`) for non-interactive signing
and uploads. Generate one in App Store Connect → Users and Access → Integrations
→ Keys. The shipped pipeline reads it from the `ASC_KEY_ID`, `ASC_ISSUER_ID`
and `ASC_KEY_BASE64` secrets (§2); if you drive the upload yourself, export it
under whatever names your own tooling expects.

For certificates and provisioning profiles, pick one of:

- **Xcode automatic signing** — simplest for local builds and Xcode Cloud.
- **A shared signing repo** (e.g. Fastlane `match`) — store certs/profiles
  encrypted in a private git repo; each machine/CI runner fetches them. `match`
  works with any private repo you control.
- **Manual** — export a Distribution certificate (`.p12`) and the provisioning
  profiles, import them into the build keychain in CI.

In CI, create a dedicated keychain, import the certificate, and select the right
provisioning profile via the export options when archiving.

---

## 6. Build & archive

```bash
# Generate build-time config (also run automatically by the Xcode build phase)
./Runscripts/generate_secrets.sh

# Archive, with the build config the release ships
xcodebuild -project polkadot-app.xcodeproj \
  -scheme polkadot-app \
  -configuration Release \
  -archivePath build/polkadot-app.xcarchive \
  TRINITY_STACK_BUILD_CONFIG=stacks/release.build.json \
  archive

# Export a signed .ipa (provide an ExportOptions.plist describing the method,
# team id and provisioning profiles)
xcodebuild -exportArchive \
  -archivePath build/polkadot-app.xcarchive \
  -exportOptionsPlist ExportOptions.plist \
  -exportPath build/
```

A minimal `ExportOptions.plist` for App Store distribution:

```xml
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
  <key>method</key><string>app-store</string>
  <key>teamID</key><string>YOUR_TEAM_ID</string>
  <key>uploadSymbols</key><true/>
</dict></plist>
```

Use `method = ad-hoc` (or `development`) for Firebase App Distribution builds.

---

## 7. Distribute to TestFlight

After exporting an App Store `.ipa`, upload it with Apple's notarised tool using
your App Store Connect API key:

```bash
xcrun altool --upload-app -f build/polkadot-app.ipa -t ios \
  --apiKey "$ASC_KEY_ID" \
  --apiIssuer "$ASC_ISSUER_ID"
```

(`xcrun altool` reads the `.p8` from `~/.appstoreconnect/private_keys/` or
`./private_keys/`. `xcrun notarytool`/`Transporter` are alternatives.)

The build then appears in App Store Connect → TestFlight. Add it to internal or
external tester groups there, or automate group assignment with the App Store
Connect API.

---

## 8. Distribute to Firebase App Distribution

Build an `ad-hoc` signed `.ipa`, then upload with the Firebase CLI:

```bash
firebase appdistribution:distribute build/polkadot-app.ipa \
  --app "$FIREBASE_APP_ID" \
  --groups "$FIREBASE_GROUPS" \
  --release-notes "Your release notes"
```

Authenticate the CLI with a Google service account that has the **Firebase App
Distribution Admin** role (`GOOGLE_APPLICATION_CREDENTIALS` pointing at the
service-account JSON, or `--service-credentials-file`).

---

## 9. Crash symbols (Sentry)

Sentry is **linked only when the build environment sets `ISSUE_MONITORING=sentry`**.
`Packages/IssueMonitoring/Package.swift` reads it at resolve time, so without it
sentry-cocoa never enters the dependency graph.

Fastlane sets the variable for every configuration except `Release`, caches
resolved packages per flavour, and `verify_no_issue_monitoring` fails the build on
any Sentry symbol or DSN found in the archive. Local `Debug` builds and the nightly
simulator build also run without Sentry, since neither sets the variable.

The **"Upload Debug Symbols to Sentry"** Xcode build phase uploads dSYMs on all
configurations except `Debug` and `Release`, and only when `sentry-cli` is
installed; otherwise it prints a warning and continues. The `distribute_testflight`
lane skips its `sentry_debug_files_upload` for `Release` on the same grounds.

> The build phase currently hardcodes `SENTRY_ORG` and `SENTRY_PROJECT` (set to
> the upstream project). **Change these to your own org/project** — or remove
> the build phase entirely — before uploading symbols from your own builds.
> Authenticate `sentry-cli` with a `SENTRY_AUTH_TOKEN` in your environment.

---

## 10. The default CI/CD setup

The repo ships a GitHub Actions pipeline (`.github/workflows/`) driven by Fastlane
lanes (`fastlane/`): PR build and tests, plus TestFlight and Firebase
distribution. Distribution workflows are manual (`workflow_dispatch`) and gated to
named maintainers. The pipeline is preconfigured for the upstream project — a fork
supplies its own GitHub Actions secrets, `match` signing repo, and runners to run
it. The steps above (§5–9) are what the lanes automate.

The secrets the workflows expect are listed in §2 under "Signing & distribution",
grouped by whether they are required for any signed build, required for a
particular distribution target, or optional. A fork also needs to repoint
`fastlane/Matchfile` and `.github/actions/install` at its own `match` repository,
and `fastlane/Appfile` at its own Apple team.

Keep every credential in the GitHub Actions secret store — never commit
`env-vars.sh`, the real `GoogleService-Info` plists, signing certificates, or API
keys.
