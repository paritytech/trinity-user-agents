# TrUAPI

TrUAPI (Triangle User-Agent Programming Interface) is the API surface that hosts like the Polkadot Desktop Browser
expose to the products that run inside them. One Rust crate defines the contract, a code generator produces a typed
TypeScript client, and hosts and products implement against the same shared types.

> [!WARNING] The following is a prototype, reference implementation, and proof-of-concept. This open source code is
> provided for research, experimentation, and developer education only. This code has not been audited, is actively
> experimental, and may contain bugs, vulnerabilities, or incomplete features. Use at your own risk.

[![License](https://img.shields.io/badge/license-MIT-blue.svg?style=flat-square)](./LICENSE)
[![CI](https://img.shields.io/github/actions/workflow/status/paritytech/trinity-user-agents/ci.yml?branch=main&style=flat-square&label=ci)](https://github.com/paritytech/trinity-user-agents/actions/workflows/ci.yml)
[![Docs](https://img.shields.io/badge/docs-rustdoc-blue?style=flat-square)](https://paritytech.github.io/trinity-user-agents)
[![Playground](https://img.shields.io/badge/playground-live-success?style=flat-square)](https://truapi-playground.paseo.li/)

## Epoca integration source

This branch integrates the published TrUAPI 0.26 source
[`14b1e2a4`](https://github.com/paritytech/trinity-user-agents/commit/14b1e2a499c606363340d02702b35c63a8c0a0c7)
with Epoca's JAM, Chat and Profile integration at
[`05f5c8ce`](https://github.com/paritytech/trinity-user-agents/commit/05f5c8ce7e962ce440e9d89a600e333fc2072a84).
It is not the unmodified published 0.26 package.

`System.hostInfo` also includes the trailing `truapiVersion` string introduced by
[`d61da555`](https://github.com/paritytech/trinity-user-agents/commit/d61da555f331dd03f7d96cfcab7fcf42ad624b3b).
The deployed Playground requires that field even though it reports SDK version
0.26.0; the published 0.26 tag alone does not include it. The remaining unreleased
upstream changes are not part of this backport.


## Documentation

- [TrUAPI reference](https://docs.polkadot.com/reference/apps/protocol/truapi/)
- [Rust API reference](https://paritytech.github.io/trinity-user-agents/)
- [Draft: Host-owned native Chat and main-purse payments](docs/rfcs/native-chat-main-purse.md)
- [Draft: Profile disclosure audiences and host-rendered contacts](docs/rfcs/profile-disclosure.md)
- [Labels](docs/labels.md)
- [Rust rules](docs/rust-design.md)
- [Building the apps for development](docs/local-app-builds.md)
- [App update prompt](docs/app-update-prompt.md)
- [Moving an e2e suite to the TrUAPI test host](docs/migration/test-host.md)
- [Funding modality](docs/design/funding-modality.md)
- [Building a funding provider](docs/guides/funding-provider.md)
- [TrUAPI API design guidelines](docs/guides/api-design.md)

<!-- TODO: Add hero screenshot of the playground showing methods + a live call/response. Capture with a screenshot tool, save to `assets/screenshots/playground.png`, then place it here. -->

## Try it

Browse the published Rust API docs at [paritytech.github.io/trinity-user-agents](https://paritytech.github.io/trinity-user-agents).

The interactive playground lets you browse every method, edit request payloads, and call or subscribe to them live
against a connected host. It also drives an end-to-end **Diagnosis** that produces a per-host pass/fail report
([playground/README.md → Diagnosis](playground/README.md#diagnosis)). The explorer aggregates those reports into a
cross-host **Compatibility** matrix
([explorer/README.md → Host compatibility matrix](explorer/README.md#host-compatibility-matrix)).

**Live:** [truapi-playground.paseo.li](https://truapi-playground.paseo.li/) (open from inside the Polkadot Desktop
Browser)

## Install the CLI

`truapi-host` runs a TrUAPI host on your machine, so you can develop and test a product without a phone or a desktop
host build:

```bash
curl -fsSL https://raw.githubusercontent.com/paritytech/trinity-user-agents/main/scripts/truapi-host-installer.sh | bash
```

Prebuilt for macOS on Apple silicon and Linux on x86_64 and arm64. No Rust toolchain or checkout needed, and it keeps itself up to date. A workflow installs the same binaries with [`install-truapi-host`](rust/crates/truapi-host-cli/README.md#in-github-actions), pinned to a CLI release. `/script` opens a persistent TypeScript project with the Product SDK quickstart, pinned published dependencies, and editor types. Use `/script --run` to rerun it or `/script --edit` to edit without running. Projects survive session cleanup. See the [`truapi-host-cli` guide](rust/crates/truapi-host-cli/README.md) for setup and existing project scripts. Release checks install and typecheck the default SDK template against the public registry.

`truapi-host signing-host --session <name>` opens an interactive session and
restores or creates its signer. `/session <name>` switches to the saved account
or resumes an unfinished setup. In `exec` mode, `--session` selects the command's
session; inspection and clearing commands do not create accounts. A username
base such as `workbench` selects the most recently created local session with
that base; `workbench.42` selects that exact session. Creating an account from a
session name requires at least six lowercase ASCII letters after digits and
separators are omitted. A new `/session foo` fails immediately as too short;
existing saved accounts and aliases still restore normally.

CLI approval reviews belong to their waiting request. Cancelling a signing
request withdraws both its chain-permission prerequisite and its signature
review; disconnecting its product socket also removes the review. Withdrawn
queued reviews are skipped, late answers cannot authorize them, and the command
draft is restored before the next request is reviewed.

The signing host registers its built-in full and lite personhood keys when an
authorized product first lists `peopl.<network suffix>` (for example,
`peopl.paseo`). The first listing reads People-chain metadata; later listings
reuse the saved registrations, including after restart. Registration makes the
handles discoverable; proof creation still checks permission and ring membership.
The `listRingVrfKeys` example checks that both built-in keys are discoverable
under `peopl.paseo` on Paseo.

Local signing-host product clearing revokes only that product's grants and
in-flight authority. Unrelated products and account-scoped authority remain valid.
Reactivating, replacing or clearing the account still invalidates every prior
authority snapshot. Resource reviews and allowance-cache commits revalidate
the relevant product and account before granting or retaining authority.
Contact resolution, picking and labels use the same product-scoped authority
check. Independent directory-mutation fences still apply: product clearing
invalidates the shared contact directory, so an interrupted selection must be
retried without treating an unrelated product clear as account disconnection.
Labels invalidated while drawing are withdrawn before the call returns;
directory-only invalidation reports an interruption, not `NotConnected`.

Preimage lookups that miss the core's cache read the selected network's Bulletin
node through `bitswap_v1_get`. The CLI verifies the returned bytes against the
requested key and keeps missing lookups subscribed until the blob arrives.

Bulletin submissions read the nonce and runtime metadata from current best-block
state, but bind the 64-block mortal signature to a finalized checkpoint. A best
block abandoned after dry-run therefore cannot invalidate the mortality anchor.
If finality lags beyond that window, submission fails before broadcast rather
than silently signing against an expired checkpoint. Existing submission
deadlines and bounded rejection retries are unchanged.

Product scripts and `truapi-host dev` use the same web API permission checks from `js/container`. Dev loads the
container through a blocking script tag in your existing browser. Scripts run in Bun and retain filesystem, environment
and process access.

To build from source, run `make headless install` with stable Rust, the nightly pinned in `nightly-toolchain` with rustfmt, Node.js 22 or newer, and
Bun installed. The target installs missing workspace build tools and regenerates the Rust and TypeScript sources before
compiling. CI tests this command in both a fresh checkout and one with stale generated files, then runs a product script
through the installed CLI. Code generation and the workspace documentation check reject rustdoc warnings. These checks
are part of the required `CI Status` gate. CLI packaging tests also build an isolated runner and verify it outside the
source checkout.

## Usage

`@parity/truapi` is the low-level generated protocol client. Product apps should normally use a higher-level product
SDK, such as [`paritytech/product-sdk`](https://github.com/paritytech/product-sdk), while SDK and host-integration
layers can depend on this package directly.

```bash
npm install @parity/truapi
```

```ts
import {
  asProductId,
  createClient,
  createMessagePortProvider,
  createTransport,
} from "@parity/truapi";

const transport = createTransport(createMessagePortProvider(port));
const truapi = createClient(transport);

const result = await truapi.accountManagement.accountGet({
  productAccountId: { dotNsIdentifier: asProductId("my-product.dot"), derivationIndex: { tag: "Index", value: 0 } },
});
```

Product identifiers use `ProductId` throughout the protocol and host APIs.
Rust exposes this version-independent type as `truapi::ProductId`.
The client receives typed IDs from the host; `asProductId` brands an explicit
string without parsing or loading WASM. Rust validates IDs at the host boundary.
Swift's `try ProductId("my-product.dot")` and Kotlin's
`ProductId.parse("my-product.dot")` call Rust once. Kotlin also provides
`ProductId.fromName("my-product", "dot")`; both return `Result<ProductId>`
so callers explicitly handle invalid input. Kotlin's `executable(kind)` and
`owner()` methods expose their failures the same way. Both platforms
own the resulting immutable values. Browser hosts use their existing worker
runtime's `parseProductId` method, which also answers the id the host's stack
serves the name under and rejects a name it does not serve.
Native callers use Rust for product names, executable ownership, and share-link parsing and formatting.
Both native hosts use Rust's `ExecutableKind` for executable selection and
its label mapping for manifest discriminators.
Product ID methods and their rule tests live in [product_id.rs](rust/crates/truapi/src/product_id.rs).
Product links require an explicitly supplied network suffix; both direct names
and `.li` links must match it. Share-host recognition and enumeration use one
Rust suffix policy. Rust defines the `polkadotapp` deeplink and
`polkadot` content schemes shared by both native hosts. Both native hosts stop
content loading on resolution errors or missing executables. Products without
a manifest explicitly serve their app from the base name.
Rust's reserved identity constructors return `ProductId` directly from the
validated network suffix.
The Android app's fixed reserved identities also return `ProductId` directly;
an unsupported configured network is a bug and fails the internal unwrap.

The transport retries iframe bootstrap until the host channel arrives and rejects unanswered
requests after a bounded deadline; pass `requestTimeoutMs` to `createTransport` to override it.

See [`js/packages/truapi/README.md`](js/packages/truapi/README.md) for the full client reference.

`account.deviceChat` is the Host-owned native Chat cryptographic and custody boundary
(`Account::product_device_chat` in Rust). Account method 12 initializes a private device, binds authenticated peers,
opens supplied native ciphertext, and prepares ordinary messages or reviewed Coinage payments. Products own ordinary
Chat transport, subscriptions and acknowledgments. Retired method 11 and its raw Open/Seal/proof operations are
unsupported, including over SSO. Guest and Host must upgrade together.

The signing Host owns the device secret, encrypted roster/outbox, payment WAL, and spendable memos. Chat-authority
permission is not spending permission: every outgoing main-purse payment requires a separate trusted Host review. Stable
retries resume the same recipient/amount operation; incoming batches require durable custody and complete claim plans
before acknowledgment. Delivery acknowledgment and finalized clearing are separate states.

Signing hosts can use the host-private `getNativeChatContacts()` directory for trusted Contacts UI. It restores
authenticated, ready peers from authorized native Chat products, scopes them to the active wallet and People chain,
and never exposes a product or SSO directory method. Actors opened on this version are durably indexed; historical
unindexed Chat products must be opened once before their peers can appear. Pairing hosts do not supply this directory.

Contacts trait 20 retains the single picker at method 0, adds `pickMany({ selected })` at method 1, and
`placeLabels({ surfaceWidth, surfaceHeight, slots })` at method 2. Multi-select confirmation returns only
wallet-scoped handles, including a confirmed empty selection; dismissal never edits the audience. Host-owned
labels show directory usernames or account fallbacks independently of Profile photos, without returning names,
accounts or per-slot availability. Selections and placements are bounded to 256 entries; unresolved initial
selections fail closed. Hosts implement `pickContacts(product, ContactSelection)` and
`placeContactLabels(product, PlacedContactLabels)` through the canonical native/WASM/worker callbacks.

Profile V2 presentation opens host-owned feedback even when no live contact reference has arrived.
`PresentedContactProfile.shared` holds the reference and freshness timestamp when present; `None` requests an
empty-profile view. The host receives the verified contact name, while the product receives the same success reply
for shared and absent information. Storage failures and invalid handles are not presented as an empty profile.

The [native Chat/main-purse RFC](docs/rfcs/native-chat-main-purse.md) specifies the method 12 request/response and
compatibility contract, device eligibility, custody-before-ACK rule, and delivery versus clearing semantics. It is a
draft for review in #709, not an approved standard or a release claim. It builds on
[RFC 0017's](docs/rfcs/0017-coinage-payment.md) main-purse custody model without implementing its general
purse/receivable/cheque APIs. Chat amounts are `u64` cents of the trusted selected Coinage asset; RFC 0017's `u32`
dotUSD-cent `Balance` is not an interchangeable type. Method 12 provides payment cards, not a product-visible wallet
balance.

The Coinage engine uses the current iOS MAIN_PURSE/page-0 paths: `//coinage//4294967295//0/<index>` (soft item) and
`//coinage-ring-vrf//4294967295//0//<index>` (hard item). Snapshot version 3 rejects legacy `//pps` snapshots without
modifying them; old counters, reservations and pending memos must not be reinterpreted under the new keys. Native iOS
CoreData/Keychain and Host snapshots are still separate: do not operate both allocators for the same wallet. Same-wallet
integration requires explicit state reconciliation and a single allocator owner. Competing native and Rust allocators
able to spend the same inventory are a release blocker, not an acceptable temporary integration state. Runtime storage
keys and asset-instance encoding come from metadata. Instance-scoped runtimes require a trusted `coinage_instance_id`;
the encrypted wallet binds that selection permanently, so a configuration change cannot retarget pending claims or
payments.

After unlock, Host-owned recovery resumes accepted wallet commitments independently of an open guest or Chat grants.
It does not subscribe to ordinary Chat traffic or receive new messages for a closed product. Logout or session replacement
fences the old recovery work. This is in-process wallet recovery, not OS wake support or a background Chat receiver.

Native push-token announcements are validated as private metadata, including when batched with iOS acceptance controls.
Their timestamps are checked and their digests bind replay detection; token credentials are discarded rather than
persisted or exposed to the guest. This actor has no mobile push provider and does not wake a backgrounded native
client.

Native requests and acknowledgments use the sender's own outgoing identity or device session; responses do not reuse the
original requester's session. Authenticated request replay repairs queued acknowledgments from the old reversed route
without replacing message or payment commitments. Outgoing payment readiness requires at least one active, keyed peer
device to acknowledge the legacy-device revocation update. Payment envelopes include only those acknowledged devices, so
an offline advertised device does not block an eligible recipient. Payment acknowledgments must come from a recipient of
the committed envelope. Authenticated roster changes reset eligibility; retries preserve the payment identity and exact
memo when rewrapping for the updated recipients. Ordinary chat does not require these revocation acknowledgments.
Incoming payments instead require an authenticated admitted sender and durable memo custody and claim plans before
acknowledgment; they do not use that outgoing readiness gate.

Native HOP history is expanded privately, including nested compacted batches; all payment claim plans and file
references are durable before either HOP or statement acknowledgment. Attachments use trusted Host selection/export,
bounded encrypted chunk storage, resumable uploads/downloads and immutable retry IDs/ciphertexts. Guests receive
metadata, progress and opaque file IDs, never claim tickets, URLs, source handles or file bytes. Uploads require the
existing Bulletin allowance and Preimage-submit permission; this grants no Coinage spending authority. HOP connections
use the live trusted Bulletin WSS allowlist, not arbitrary guest endpoints.

Protocol/storage fixtures cover acceptance loss, restart and download after pool deletion. This is not evidence of a
funded native-device round trip. Attachment-bearing first-contact welcomes and call signaling remain rejected.

Native Chat wire, cryptography, attachment codecs, and secret-zeroization changes are included in the workspace's
`truapi-chat-v2` crate. Building the Host requires neither a local Cargo override nor an unpublished guest SDK checkout.
Distributing the runtime also requires the exact modified Corresponding Source, not only the base repository URLs in the
notices.

The [permission model](docs/rfcs/0002-permission-model.md) separates outbound domain access from `OpenUrl` external
navigation and requires `Notifications` for push delivery. Hosts preserve the user's `AllowOnce`, `AllowAlways`, or
`Deny` choice; Rust owns one-use grants for Rust-backed executions. Android permission prompts belong to one request and
close when it finishes or is cancelled, including cancellation while the app is backgrounded.

Background receiving appends actions 2–7 to Notifications without changing send/cancel.
The resident Rust service owns consent, revision-fenced watches, authenticated delivery,
receipts and activation; each product execution supplies an immutable verified authority.
The browser's single-writer `WasmNotificationReceiver` uses the same service without
starting a wallet or product runtime. Enrollment needs a host receiving adapter and
separate consent; unsupported hosts report that explicitly. Logout revokes locally
without waiting for a relay. See the [host receiving contract](js/packages/truapi-host/README.md)
and [product notification helpers](js/packages/truapi/README.md). These hooks do not
establish OS/provider delivery guarantees or replace the separate PolkaVM runtime.
Relay revocation and synchronization acknowledgements use the full receiving
authority, so retained records from a previous account or verified artifact cannot
revoke the current enrollment.

The shared Rust core asks privileged products (`PrivilegedProduct`: `peopl`,
`dim2` and `stash`, on every supported network) only for legacy-account
signing other than watermarked raw bytes. This trust does not grant access to calling, JAM peers, Chat authority,
profile disclosure or statement quota. Device permissions still need
the OS grant. A funding provider the host's funding configuration lists gets
remote permissions alone without a prompt, for as long as it is listed.

Native hosts read the privileged products from `privileged_products`, which
lists each with what the host uses it for: the chat it places, the Pocket card
it pins and the Collectibles slot it fills. `personhood_product_id` names the
product a host derives the person keys and the identity account under.

## Repository layout

```
rust/crates/
  truapi/                Rust traits, versioned envelopes, latest payload re-exports, and the
                         host runtime (feature `runtime`): dispatcher, typed SCALE logic,
                         chain signing, WASM surface, host syscall traits
  truapi-client/         generated transport-neutral no-std client codecs and execution catalogs
  truapi-codegen/        rustdoc JSON to TypeScript client + Rust dispatcher
  truapi-macros/         TrUAPI wire annotations and inter-host SSO proc macros
  truapi-provider/       Network provider backends (WebSocket RPC or smoldot light-client) and chain-access traits
  truapi-polkavm-host/   Optional native composition of truapi and a pinned PolkaVM runtime
  truapi-verifiable/     Ring-VRF operations over `verifiable`; a lazily loaded WASM module in the browser
  trinity-stack/         Trinity stack descriptors: parse, verify, sign, links, reader state,
                         refresh policy, the known stacks' links; conformance vectors and
                         JSON Schema
js/packages/
  truapi/                  @parity/truapi TypeScript client
  truapi-host/            @parity/truapi-host: WASM-backed host runtime; entries `.`
                          (shared host types), `/web` (iframe + Web Worker),
                          `/node` (worker thread), `/worker-runtime`, and the
                          test host: `/testing`
                          (createMockHost), `/testing/playwright`,
                          `/testing/server`, `/testing/client`,
                          `/testing/dev-accounts`, `/testing/host-page`
  truapi-provider/         @parity/truapi-provider: WASM ChainProvider backends
                          (embedded smoldot light client + remote WebSocket RPC)
  trinity-stack/           @parity/trinity-stack: the trinity-stack crate as WASM, plus
                          reading with a store and publishing; `/reader` keeps stacks
                          current from build copies the `trinity-stack` CLI writes
js/container/              TS lockdown container for the iOS host web view; bundles into
                           ios/truapi-host/Sources/TrUAPIHost/Resources/truapi-container.js;
                           owns the host connection whose frame channel products encode over
android/truapi-host/       Kotlin host adapter package over the truapi UniFFI core;
                           published to GitHub Packages as io.parity:truapi-host-android
                           (AAR with per-ABI cdylibs; see android/truapi-host/README.md)
android/truapi-provider/   truapi-provider-android: chain transport AAR (bindings + cdylib)
ios/truapi-host/           Swift host adapter package over the truapi UniFFI core
ios/truapi-provider/       TrUAPIProvider Swift package: chain transport over UniFFI
playground/                Interactive Next.js playground (truapi-playground dotNS label)
hosts/ios/                 iOS host app; resolves the core from this tree
hosts/android/             Android host app; resolves the core from this tree
hosts/dotli/               dotli host, vendored as a submodule
hosts/imports.json         Source repository and imported revision per host
e2e/host-playground/       host-playground suite run inside the native host apps; see its README
e2e/native-ui/             Maestro flows through the native host apps' own screens; see its README
stacks/                    Generated link and signed descriptor of each signed known Trinity stack, which
                           host builds bundle, and in light-specs/ the light specs truapi-host ships for
                           its built-ins; scripts/update-stacks.sh writes them from the crate's list.
                           Also Parity's host build configs (*.build.json), each naming one of those stacks
docs/                      Design docs, RFCs, feature proposals
scripts/codegen.sh         Regenerate the TS client from the Rust source
scripts/refresh-host-import.sh
                           Refresh a vendored host tree from its source repository
scripts/battery.sh         Run the generated battery against both headless CLI host roles,
                           plus the Pocket phase a Worker execution serves
scripts/cli-backends-e2e.ts
                           Run the CLI on both chain backends and compare what each serves
scripts/bundle-size.mjs    Measure the JS and WASM the truapi-* packages ship, against a baseline
scripts/ci-gates.py        Evaluate .github/hosts.json, what each host is built from, into the
                           ci.yml change gates
scripts/publish-app-update-values.mjs
                           Set a nightly app's latest update-prompt build in Remote Config
```

The PolkaVM application runtime, GPU/UI wire contracts, and browser runtime
live in
[`paritytech/polkavm-host-runtime`](https://github.com/paritytech/polkavm-host-runtime).
Native hosts that need both runtimes link the optional `truapi-polkavm-host`
composition crate; the base `truapi` remains PolkaVM-free. Browser hosts
consume `@parity/polkavm-browser-runtime` directly; browser assets are not
shipped from this repository.
The native composition pins release `v0.3.2-rc.9` at immutable source revision
`959ad63f7312a2f4598b9f718ccc2516927cbbff`; `Cargo.toml`, `Cargo.lock`, and
`truapi-polkavm-host`'s public provenance constants identify the same runtime.

The native JAM peer transport's live fixture targets JAM-TEST-INSTANCE.
Run `cargo test -p truapi --features mock --test live_jam_test_instance -- --include-ignored`
with network access to its six validators; see the
[peer transport contract](rust/crates/truapi/RUNTIME.md#jam-peer-transport).

Taking a screenshot opens **Report app issue** wherever the shake-opened Debug
menu is, which is every build except the store submission: `DEBUG_TOOLS_ENABLED`
on Android, false only for the `release` build type, and `TESTNET_FEATURE` on
iOS, unset only for the `Release` configuration. Android screenshot detection
requires Android 14+.
The modal includes a snapshot of the app screen, a description, and ZIP logs.
Send uploads the report through [issue-proxy](https://github.com/paritytech/issue-proxy).
Configure these Firebase Remote Config string parameters for each mobile environment:

| Parameter             | Value                                                     |
| --------------------- | --------------------------------------------------------- |
| `issue_proxy_url`     | Full HTTPS endpoint, including `/v1/issues`               |
| `issue_proxy_api_key` | The proxy's `ISSUE_PROXY_API_KEY`, sent as a bearer token |

Both hosts use the app's existing Remote Config readiness path before reading the URL and key. There are no bundled
defaults; missing configuration shows an error. Remote Config values are readable by clients, so the GitHub credential
stays on the proxy and must never be placed here. The thank-you popup appears only after HTTP 201. Uploads include PNG
screenshots up to 10 MiB and ZIP logs, with a 25 MiB limit for the whole multipart request. The Debug menu and **Share
logs** remain available.

See the [proc-macro guide](rust/crates/truapi-macros/README.md) for typed SSO handlers, their shared response envelope,
and the macro implementation modules.

The Swift host adapter (the `TrUAPIHost` SPM package over the truapi
UniFFI core) lives under [`ios/truapi-host/`](ios/truapi-host), with its SPM
manifest at the repo root (`Package.swift`) so apps can consume it as a git-URL
dependency. The UniFFI bindings and the container bundle are gitignored build
outputs; `scripts/rebuild.sh` regenerates them along with the xcframework
(`make xcframework` + `make uniffi`); see
[`ios/truapi-host/README.md`](ios/truapi-host/README.md).
The container publishes `window.__HOST_API_TRANSPORT__`, a frame channel over its
host connection. Each product's SDK builds its own client over it.
The [container permission boundary](js/container/README.md) documents the protected
operations and the built-ins that remain mutable for product compatibility.
Native bindings expose the canonical Rust domain and protocol value types;
native-only adapter types are limited to lifecycle and callback behavior.
Native hosts must create an app-private directory excluded from device backups
and pass its path as `HostRuntimeConfig.database_directory` (`databaseDirectory`
in Swift and Kotlin). The shared core opens SQLite once; product executions keep
their own callbacks and consent scope while sharing that database. The store is
not compiled into the browser WASM bundles. See the
[core database contract](rust/crates/truapi/RUNTIME.md#core-database).

Rust hosts access their shared `WorkerManager` through `host.workers()`. The first
claim requests a worker. The last release cancels a queued start or stops
the worker if startup has begun. On native and web, Rust
publishes an attempt as running once its module has started and its transport has
a live connection. A reload keeps consumers pending until the replacement runs.
The manager resets its retry delay after more than a minute of uninterrupted
worker uptime. Time spent waiting for a connection does not count.
Releasing a claim ends its pending `waitForExecution()` calls, even if another
consumer keeps the worker running.
Only the host that issued an attempt can connect its execution. Renders and
funding calls share the newest live connection and fall back to a surviving one.
Native and web engines receive a `WorkerAttempt` for each start. The engine opens
its execution through the attempt and returns a `WorkerLaunch` whose `stop()`
cancels startup or stops the running worker.
The [iOS host](hosts/ios/polkadot-app/Modules/Products/TrUAPI/Worker/WebViewWorkerHost.swift)
uses a [worker builder](hosts/ios/polkadot-app/Modules/Products/TrUAPI/Worker/TrUAPIWorkerBuilder.swift)
to create one headless WebView per attempt. Chat and Pocket share the same worker
when both hold a claim for the same product. Their [render subscriptions](hosts/ios/polkadot-app/Modules/Products/TrUAPI/Worker/ProductWorkerRuntime.swift)
keep the last tree on screen and draw again when the worker reconnects or restarts.
Failed renders retry with a delay that grows from one to thirty seconds. Chat also
retries a render that completes without drawing. Pocket keeps its cached face.
On Android, Chat binds its messaging surface before `ProductChatWorkerFactory`
claims the worker. The claim ends with the Chat extension. A worker already
running for Pocket uses the same surface.
The entry module and its same-origin imports can fail startup.
An exception in a separate page script leaves the worker running.
The [Android SDK](android/truapi-host/README.md#shared-product-workers) closes
worker state streams and rejects new worker commands when the runtime closes.
A native wallet that runs its own SSO transport opens one SSO service per peer with `openSsoService` and passes it each incoming message; `prepareDisconnectRequest` builds a wallet-initiated disconnect. The core binds each service to the wallet activation that authenticated the peer. The [iOS SDK guide](ios/truapi-host/README.md#sso-session-handling) and the [Android SDK guide](android/truapi-host/README.md#sso-session-handling) give the call sequence.
See the core's [inter-host SSO design](rust/crates/truapi/RUNTIME.md#inter-host-sso)
for typed handlers, canonical resource types, and consent bound to the signing session.

Rust embedders use `HostRuntime<PairingHost>` with a paired wallet or `HostRuntime<SigningHost>` with a local wallet. Product connections use the host’s accounts and session with either the default platform adapters or adapters supplied for a native execution. Both roles accept optional chat and contacts adapters through `with_platforms`. The shared runtime installs platform adapters, tracks product workers and loads images.

`HostAccounts` serves every product account operation on both host roles: it checks access, confirms signing and allocation requests with the user, keeps grants in its `HostGrantStore` for one wallet activation or across sessions for the same pairing, and signs with delegated keys. Wallet work sits behind an `AccountHolder`: `WalletAccountHolder` on a signing host, or `RemoteAccountHolder` on a paired host, which sends wallet operations to the phone; the phone confirms signing, transaction, VRF and allocation requests again. `RemoteAccountHolder` derives entropy and contact handles from the paired session itself and refuses exact statement proofs, which a paired host signs only with a kept AutoSigning key. One `ProductConsent` per runtime holds account-access decisions and runs their prompts. `PairingHost` and `SigningHost` build these parts for their role. `SigningHost` owns login, logout and the wallet lifecycle; on a paired host `SsoRequestService` owns login and the paired session, and `PairingHost` owns logout; see [runtime ownership and lifecycle](rust/crates/truapi/RUNTIME.md#the-two-roles).

Each product connection is served by a `ProductRuntimeHost`, which combines `HostAccounts`, a `HostSession` (`SigningHost` or `SsoRequestService`) for login, disconnect and identity lookup, and a per-product `ProductConnection` for adapters, permissions and action streams.

SSO session, responder identity and handshake payload structs zeroize their fields on drop; debug output redacts their secret fields.
Product and SSO signing share canonical payloads and the one-byte `OptionBool`
encoding for `with_signed_transaction`.

### JS Host SDKs

JS hosts integrate the Rust core through [`@parity/truapi-host`](js/packages/truapi-host), a single package with
tree-shakeable subpath entries:

- `@parity/truapi-host` (the `.` entry) exposes shared host runtime types and generated callback contracts.
- `@parity/truapi-host/web` wires the WASM provider into a browser host: the iframe MessageChannel handshake
  (`createIframeHost`) plus `createWebWorkerProvider`.
- `@parity/truapi-host/worker-runtime` is the Web Worker entrypoint so the WASM core can run off the page main thread.

`createWorkerHostRuntime` shares the native core while `createProvider(product, callbacks)` binds platform callbacks to
one product execution. The host UI disposes that execution's pending consent when its provider closes; wallet
authentication and storage remain core-owned. See the [host SDK](js/packages/truapi-host/README.md) for lifecycle details.
- `@parity/truapi-host/markers` carries `CORE_MARKERS`, the core's table of which log markers may
  leave the device, on its own entry so reading telemetry policy pulls in no host runtime.
- `@parity/truapi-host/web` wires the WASM provider into a browser host: the iframe
  MessageChannel handshake (`createIframeHost`) plus `createWebWorkerPairingHostRuntime`.
- `@parity/truapi-host/node` runs the same pairing host in a Node process, with the core in
  a `node:worker_threads` thread (`createNodePairingHostRuntime`, `createHeadlessHostCallbacks`).
- `@parity/truapi-host/worker-runtime` is the Web Worker entrypoint so the WASM core can
  run off the page main thread.

### Host-owned calling

The optional `Media` service uses prototype wire trait 218. Products receive opaque
session handles, call state and picture rectangles. Capture, SDP, ICE, credentials,
transport statistics and video rendering stay in the trusted host.

Browser, Android and iOS backends connect directly when possible, with host-configured
TURN as a fallback. STUN and TURN are optional; products never supply ICE servers or
receive peer network details. Calling consent is scoped to the authenticated product,
account and network, independently of microphone and camera permission.

`yarn e2e:media` in `playground/` runs the browser backend's Playwright suite by hand,
since no CI job does. It needs `js/packages/truapi-host` built and a coturn `turnserver`
on the `PATH` or named in `TRUAPI_MEDIA_TURNSERVER`.

### Chain transport

The runtime registers each live product before it starts chain work. Pending and
ready connections share an entry within that product's registry. Closing a product
removes its registry, rejects delayed setup, and aborts its established follows;
closed product IDs are not retained.

Statement submissions and allowance operations reuse the core's People-chain RPC
client. Statement subscriptions each open their own connection.

A host that serves chain traffic itself embeds the `truapi-provider` crate: an
embedded smoldot light client addressed by genesis hash. A provider built for a
Trinity stack runs the chains of the stack's descriptor: the provider lists
where each chain's `lightSpec` is published, the host fetches it and hands the
bytes over, and the provider checks them
against the descriptor's `sha256` and the chain's genesis hash, wires each
parachain to the relay and runs the statement-store protocol where the
descriptor sets `statementStore`. A chain is unknown until the host adds its
spec, and a parachain also until the relay's is added; the chains that have
what they need run meanwhile. The crate also bundles
a chain-spec catalog for `paseo-next-v2` and `previewnet`, which a stack's
provider never consults. The light
client holds at most 32 connections at once and refuses a `connect` past that, so a
consumer that leaks them fails instead of growing; closing one hands its slot back.
The limit covers only light-client connections; connections to a remote node are
not capped. Only a provider built with `catalog()` resolves a genesis nobody
registered from the catalog, so one for remote nodes never starts the light client
for a chain its host did not name. Built with `keep_chains_running()`, a provider keeps each light-client chain
running after its last connection closes. A light-client connection holds its requests until the chain first
syncs and then forwards them in order; chain-spec queries, statement subscriptions,
Bitswap calls, the `lifecycle_unstable_*` subscription that reports the sync, and the
`sudo_unstable_*` calls answered from the client's own state are forwarded at once.
`statement_submit` is held like any other request, because its allowance is
read from the chain. Before it broadcasts, the light provider reads
`:statement_allowance:` plus the proof signer's account id at a verified best
People-chain head, so a newly granted allowance need not wait for finality.
Locally invalid encodings, expiry, encoded size and absent proofs are answered
by smoldot before this read. Missing or depleted capacity returns
`{"status":"rejected","reason":"noAllowance"}`; data exceeding the allowance returns
`dataTooLarge`. Both are failures, so the core neither caches nor acknowledges the
statement. Products can use their existing allocation-and-retry handling.
A check starts once the chain has synced. If the best head or its storage proof
cannot then be read within 15 seconds (including malformed responses),
the result is `{"status":"unknown","reason":"allowanceUnavailable"}`. The core
surfaces it in the existing statement-submit error and classifies it as unsent:
SSO request and responder retries keep their existing bounds, the SSO
`Disconnected` and `Cancel` statements read the answer and are sent again on the
same bounds, and products can retry later without requesting another allocation.
Nothing is broadcast in either failure case. A private request smoldot refuses
is answered as an error under the id the consumer sent with its submission.
A usable allowance permits smoldot to broadcast, and the provider adds
`"retention":"unverified"` to smoldot's `new` or `known` result. This verifies
capacity, not remote retention or delivery: peer-local priority, occupancy and
subsequent allowance changes can still prevent retention. A remote node's result
carries no such field, so the core answers `statementStore.submit` version 2 with
`Stored` for a node's acceptance and `Broadcast` for the light client's, and a
version 1 caller gets an empty success for both.
The remote-node RPC backend and statement subscriptions are unchanged.
On native targets every `wss` connection, to a remote node or a light-client bootnode, checks the
certificate against the webpki roots compiled into the crate, not the operating system's store.
Every artifact exposes the sync progress of a running chain (its phase, its peers on
each protocol and a stall verdict) as a watch, and the counters and gauges smoldot keeps
for it as a read.
The crate
compiles to one binary artifact per platform, each exposing the same
`ChainProvider` contract, so a consumer needs neither a Rust toolchain nor a
dependency on the crate:

- [`@parity/truapi-provider`](js/packages/truapi-provider) is the WASM build for
  browser and webview hosts, rebuilt by `make wasm` alongside the host bundle.
- [`TrUAPIProvider`](ios/truapi-provider) is the second product of the root
  `Package.swift`, an xcframework plus generated Swift bindings, built by
  `make provider-ios`.
- [`truapi-provider-android`](android/truapi-provider) is an AAR carrying the
  Kotlin bindings and the cdylib per ABI, built by
  `make provider-android-publish-local`.

A light client that starts cold warp syncs from the checkpoint in the chain spec, so
every artifact resumes from stored finalized state instead, including the relay a
parachain syncs through. The provider owns when a blob is read and written; the
host owns where the bytes live. The crate stores nothing itself: a host implements
`StorageClient` over storage it already owns, on web and native alike, so it keeps
control of quota and of whether the bytes are backed up or encrypted. A blob is
stored per stack and genesis hash, because a fork shares its source's genesis
hashes, so a store shared by two stacks must key on the stack as well. A
stack's provider starts each blob with a line naming the stack and its
`generation` and reads back only its own, so a stack that restarted its chains
starts fresh. The provider never deletes a blob: the host deletes those of a
stack or chain it no longer runs.

### Building extrinsics

The core builds its own extrinsics through `ExtrinsicService` in the `chain`
module: statement-store and long-term-storage allowances, PGAS claims, Bulletin
preimages, NFT transfers, and the CLI's dotNS registrations. A caller names the call and the
extensions it cares about; the builder fills every other extension of the
runtime's pipeline, computes each extension's value from the bytes of the
extensions after it, signs, and returns a mortal extrinsic born at the finalized
head. Submitting it stays with the caller.

The extrinsic version follows the host: `transactionExtensionVersions()` lists the
chains the host builds as V5 general transactions and the extension pipeline each
uses, and every other chain is V4. A host that never builds V5 can leave the
callback at its default, an empty list, but then the core cannot build the
allowance, PGAS or dotNS extrinsics, which are authorized by a proof and exist
only as V5. Each authorizer is a typed transaction extension (`AsResourcesExtension`,
`AsPgasExtension`, `AsDotnsGatewayExtension`) whose value encodes against the
runtime's type by name.

### Contract calls

`chain::EvmContractCaller` reads pallet-revive contracts and prepares writes.
`RuntimeApiCaller` transports support individual and batched reads of ABI data. For writes,
`dry_run` simulates as the signer and returns a prepared transaction;
`execute_until_finalized` submits it and waits for successful finalized dispatch.

```rust
let transaction = contracts.dry_run(&signer, &contract, &input).await?;
transaction.execute_until_finalized().await?;
```

### Calls products hand over

`truapi.signing.createAndSubmitTransaction` takes a SCALE-encoded call for one
of the caller's accounts. The core decodes it with
`chain::DecodedCall` against the chain's metadata and asks the user through a
`Content` review, which carries everything the prompt shows: the asking product
with the name and icon its manifest gives it, the account that signs, the call's
pallet and function, and the whole call as text. Hosts show it as given. A call
with the caller's own account needs no prompt. An approved call becomes one of
the product's durable transactions, described below. Only native signing hosts
serve it.

### Durable transactions

Native signing hosts keep a ledger of signed transactions in the core database,
so a payment or transfer is followed to a verdict across crashes and restarts.
A domain in the core registers presigned mortal extrinsics; the core broadcasts
them once the rows commit, watches each one, and decides whatever it no longer
watches from the chain. Signed bytes are never stored, so a transaction left
live by a previous process is decided by recovery rather than sent again.

Each domain registers the chain it lives on, its completion oracle and one
submission policy. A domain can also defer a transaction before it can be
signed. Its policy builds it later, and builds it again when a proven failure
is one it accepts to retry; a presigned transaction may carry a plan for that
policy too. A deferred transaction can wait for others on the same chain: it is
built once each has taken effect at a best block, and fails with one marked to
cascade.

The host keeps recovery alive. `durableWorkChanged(pending: true)` asks it to
run a background task that awaits `runDurableRecovery()`, which returns once
nothing is live: a WorkManager worker on Android, a `BGProcessingTask` on iOS.
Transactions of a domain or policy the core did not register on this start
are left as they are and do not count as live, so they resume once it is
registered again.

### PGAS claims

Native signing hosts register a PGAS claim domain with the durable engine,
for NFT transfers to depend on. `PgasClaims::claim` registers a deferred claim
of one slot into a destination account. A destination has at most one claim
waiting to be built or to reach a block, and a second claim into it is refused
with the id of the active one. A claim is built from the signed-in session,
which a signing host keeps for one account, and waits while nobody is signed
in. A refused or expired attempt is built again in a fresh slot, up to five
attempts, and no attempt is built later than ten minutes after registration.
The engine decides a claim by finding its extrinsic in a block, because
`Pgas.ClaimedGasAliases` records only the person's alias for a day and slot,
whichever claim of that slot landed. NFT transfers that must be paid
register their claims; a `SmartContractAllowance` request claims PGAS
directly, without the durable ledger.

### Products' durable transactions

Native signing hosts serve the five `Signing` calls of the
[durable transactions RFC](https://github.com/paritytech/trinity-user-agents/pull/2507) through
`product_transactions`, with a product domain on Asset Hub and one on People.
`createAndSubmitTransaction` registers a call the user confirmed, and the
domain's policy builds, signs and broadcasts every attempt with the product
account's key. It retries the failures the product's retry rules name, never a
`DispatchFailed` one. It gives up as `Abandoned` once the retries or the
deadline run out, once the origin's account differs from the one it had at
registration, or once the call no longer decodes. A call waits while nobody is
signed in. `submitTransaction` registers a
mortal transaction the product signed, which the engine tracks and never
rebuilds. Each transaction carries the product's group and key, which
`product_durable_tx` holds over the ledger. A product reads only its own groups
through `queryGroup`, `observeGroup` and `listGroups`. A product has at most 16
live transactions and names each one once. Pairing hosts and the browser answer
`Unsupported`.

### NFT purses

Native signing hosts serve the `NftPurse` API from the
[NFT purses RFC](https://github.com/paritytech/trinity-user-agents/pull/1495) over
the core database. A product creates purses it owns and lists any owner's
purses: its own freely, Root's or another product's with the user's
`NftPurseRead` grant for that owner. Every user has the Root-owned main purse.
`createItems` derives receiving keys in a purse on the hard path
`//nft//<purse>//<installation>//<index>`, under the installation the host
reports through `currentInstallation`. A tracker watches
`Scarcity.NftsByOwner` on Asset Hub at the best block for every key, and
`queryPurse` pages through the keys that hold an NFT and that no live transfer
or handoff spends. The same grant covers both.

`rebalancePurse` and `transferItem` register an operation under an idempotency
key the product chooses and return; `observeOperationStatus` follows it by that
key until it is `Cleared` or `Incomplete`. Each transfer is a deferred durable
transaction signed by the item key when it is submitted, and proven landed
when its instance is at the destination one revision on. Scarcity gives an NFT
a budget of fee-less moves (`Scarcity::MaximumMoves`); the tracker records the
moves each held NFT used, and registration decides from them whether a move is
a fee-less `Scarcity::transfer` or a paid `Scarcity::transfer_by_holder`. A
move is paid once its NFT has no fee-less move left, and a refund's move once
the NFT would reach the cheque key with none left, so the sender can still
reclaim it. A paid move first registers a PGAS claim into its item key and
waits for it as a dependency; the runtime takes the fee from that PGAS, and
the move gives up when the claim fails. A paid move is not held back by a
lock a failed fee-less move left on its key, since it clears the lock, and an
attempt that failed at dispatch, which already paid its fee, is not rebuilt.
What
each transfer spends is recorded in `nft_consumption`, whether the key is one
of ours or a cheque key, and a key a live transfer spends cannot be spent by
another. A failed transfer frees its item again. Transferring items out of Root's or another product's
purse asks the user through the `NftPurseDrain` confirmation review.

`createReceiveKey` makes a random X25519 key for a receiver. Its secret goes to
the host's encrypted storage (`encryptedStorageRead` and `encryptedStorageWrite`
on the runtime bridge: the Keychain on iOS, encrypted preferences on Android),
and the core database records only the public key, its purse and its creator.
`createCheque` hands items to a receive key or a static X25519 key: it seals
the 64-byte sr25519 secret of each item to that key with an ephemeral X25519
key, HKDF-SHA256 and ChaCha20-Poly1305, and records the items as handed off
under the cheque id, so they are spent from then on. In the same write, the
core database keeps the cheque as returned, with its source purse, destination
and creation time, in `nft_cheque`. A second cheque with the same id from the
same product answers `OperationExists`, and `listCheques` returns every cheque
the calling product created since the core started keeping them, oldest first,
so a product that lost one can deliver the same bytes again or revoke it. The
recipient deposits a cheque with one fee-less move per item, so a cheque over
items with no fee-less move left answers `ItemsMovesExhausted`, naming them,
before the user is asked to confirm; the product rebalances them first.

`deposit` opens a received cheque and registers one move per item into fresh
keys of the purse the product names, under the cheque id, and returns;
`observeOperationStatus` follows it by that id. An `Ephemeral` cheque opens with
its receive key's secret, and only the product that made the key may deposit
it, into the key's purse (`PurseMismatch` otherwise). A `Static` cheque opens
with the host's static receive key, which `staticReceiveKey` returns so a
product can publish it; for now it is the user's chat key, so it is returned
only with the user's `getUserId` identity disclosure consent. Any product may
deposit such a cheque into any purse, but a cheque whose items another deposit
already moves answers `ItemsInUse`, whichever product deposits it and under
whatever id. The item secrets go to encrypted storage after those checks and
before the moves are registered, so each move is signed from its stored secret
after a restart too. A move waits up to an hour for its cheque key to hold an
NFT, so a product need not wait for the sender's mint itself.

`revokeCheque` moves the items at the keys of a cheque the product created
back into fresh keys of the purse they left; another product's cheque answers
`ChequeNotFound`. Revoking again moves only the keys whose last move failed,
and a cheque whose keys a deposit on this device already moves answers
`ItemsInUse`.
`refund` moves the items a product deposited from a cheque back to the
cheque's keys, once every move of the deposit finalized or failed
(`DepositInProgress` before that), and the sender can then revoke them.
Whether an item can still go back comes from the core database alone: one
spent since stays and is listed as unavailable. Each is followed by
`observeOperationStatus` under `blake2_256("nft-purse/revoke" ‖ chequeId)` or
`blake2_256("nft-purse/refund" ‖ chequeId)`. Refunding out of Root's or
another product's purse asks the user through `NftPurseDrain`.

Cheques arrive over the People chain's statement store. A sender publishes a
statement under the receiver's topic whose data seals `SCALE(version, topic,
cheque)` to the key that opens the cheque, in the same sealed box as the item
secrets. `listenOneTimePayment` watches `blake2_256("nft-purse/payment-channel"
‖ receiveKey)` for a key the product made, emits that channel, then the first
cheque addressed to the key, and ends. `listenPaymentInbox` watches
`blake2_256("nft-purse/payment-inbox" ‖ identityAccount ‖
blake2_256(productId) ‖ inboxDomain)` for `Static` cheques, so a product opens
only its own inboxes. It emits the channel, then everything already stored as
one batch, possibly empty, then each batch of new cheques. Statements that do
not open, decode or match are skipped. Both emit cheques already deposited
again while the store holds them, and a dropped connection ends them with
`Other`. Receiving a cheque proves nothing about its items: `deposit` checks
them. Underneath, `StatementStoreApi` watches any topic filter as its stored
backlog in one batch, then each live page.

After a reinstall the core recovers what the purses held. It reads the
installations the seed registered in the `AccountDataStore` contract, at the
address the stack names under `contracts.accountDataStore`, and decrypts each
record with a key derived from the seed's `//datastore` account. It walks the
purse ids once across every earlier installation, since all of them share one
sequence of ids: the main purse, then ids from 0 until 10 purses in a row are
empty under all of them. In each purse it reads item keys from index 0 until
more than 1000 in a row hold nothing. Keys that hold an NFT go back under their
purse and installation, and a purse with no record is recreated, owned by Root
and named `Recovered purse <id>`. Recovery runs while a session is active, all
at one finalized block, and retries after a failure. `createPurse` waits while
any registered installation is unfinished, including one registered after an
earlier run, so a new purse never takes an id an earlier purse comes back at.
A stack without the contract leaves recovery off.

A host without a core database, such as the browser core, answers
`Unsupported` to the served calls.

### Images

Native hosts draw images with `loadImage(reference)`, as described in the
[image loader RFC](docs/rfcs/image-loader.md).
A reference is a Bulletin CID, with the format its source declares if it
declares one. The core reads the blob with `bitswap_v1_get` over its own
Bulletin connection, the call the CLI host's preimage lookup also makes, and
returns the bytes only once they hash to the CID. It passes on PNG, JPEG, GIF
and WebP, read from the file header, up to 2 MiB and 4096 pixels per side, and
rejects bytes in a format other than the declared one. A load asks again every
6 seconds while Bulletin does not hold the blob, and a second after a failed
request, such as a light client's before its first Bitswap peer connects, for
up to 30 seconds in all. The content key it returns is the CID, for keying a
host's disk cache. JavaScript bindings are deferred.

`observe_public_profile(username, options)` streams
[dotNS profile metadata](docs/rfcs/core-resolved-public-profiles.md#the-host-calls).
Native hosts emit cached metadata, then refresh missing or expired records
(one-hour TTL). Required options: `force_fresh` bypasses the TTL; `skip_stale`
suppresses expired cached values (false in app callers). Streams emit up to two
distinct profiles; cancellation or drop stops resolution. Invalid usernames
return an error subscription. SQLite stores full records and keeps the
1,000 most recently used. Cache reads use the reader pool; recency updates are
batched with profile writes or after one second. Avatar CIDs key the image cache;
only misses call `loadImage`.
WASM resolves once without caching. A lookup requires the stack's Asset Hub.

The Kotlin SDK's `observePublicProfile(username, options)` returns an ordered,
finite `Flow<PublicProfile>` with cancellation and typed terminal errors. Callers
explicitly supply both resolution options.

Android avatar views collect the profile stream for their composition's lifetime.
Each distinct avatar becomes a Coil request whose data is the canonical
`ImageReference.Bulletin`; metadata resolution runs independently of image loading.
Conversation entry forces freshness, while list and search loads use ordinary freshness. All
callers explicitly set `skipStale` to false. Coil reuses CID-keyed original bytes
on disk and decoded variants in memory without an image freshness expiry. The
displayed image remains visible during replacement, metadata errors or image errors; a profile
without an avatar restores the letter tile. Changing the username or removing the
view cancels observation and image loading. The shared Coil loader is installed
before startup initializers.

iOS contacts, search results and chat views consume
`resolvePublicProfile(username:options:)` as a finite `AsyncThrowingStream`.
Only avatar changes trigger image requests.
The public-profile factory returns `AnyImageViewModel`, which shared image views
use to retain requests while the image identity and processing settings match.
`ChatIconViewModelFactory` selects product icons or public-profile avatars for chats and contact lists.
New chat headers explicitly request forced
freshness; cells and search explicitly use the ordinary policy. All app callers
explicitly set `skipStale` to false. A cancelled header
observation retains its forced intent until an observation completes or fails.
[The CID image loader](hosts/ios/polkadot-app/Common/ImageViewModel/CID/CIDImageLoader.swift)
uses Kingfisher's cache without a freshness expiry, including on cache hits,
with a 100 MiB disk budget configured during root setup, before onboarding. It keeps
the current image while loading; avatar views cancel metadata observation and image work
when their view is reused or released.

The [CLI](rust/crates/truapi-host-cli/README.md#interactive-terminal-ui) resolves
avatar metadata with `/profile [username]`. `/profile upload <image>` publishes an
avatar as the identity's Humanity product, calling the core's TrUAPI resource
allocation and preimage methods directly.

### Remote Config values

Rust declares the 25 keys in `CoreRemoteConfig`. Each holds a boolean,
a whole number or text. The iOS and Android apps open one in-memory
`CoreRemoteConfigStore` before the runtime starts. Debug builds restore
device overrides, then both apps forward the activated Firebase values.
A synchronous read uses only Rust's in-memory table. It returns the override,
the Firebase value or the key's default, in that order.

After the first successful sync, both apps listen for Firebase updates.
The SDK fetches the changes. Each app activates them and sends Rust all
the declared keys that Firebase holds. A missing or malformed value clears
that key's Firebase value. An override stays in effect until you clear it.

On iOS, the chain registry reads `chains_v2` from Rust after the app
applies its first valid configuration. It syncs again when the value it
reads changes, including when you edit or clear an override. A factory
reset waits for pending chain writes and rebuilds the list after the
next valid fetch, even if the chain data is unchanged.

Remote Config reads the override map synchronously through the native
`HostCoreStorage` interface before the runtime starts. Builds without a
debug menu skip that slot and reject edits. Runtime storage keeps its
asynchronous callbacks, including atomic updates and key enumeration.
Both debug menus refresh when a known key's Firebase value or override
changes. Opening the list does not fetch values.

Use **Search keys** below the title to filter by part of a key name. Search ignores case and
checks only names, so hidden values stay private. Clear the search to see
device details again. Tap a number or text row to edit it. The editor for
`issue_proxy_api_key` opens empty. **Save** stays disabled until you enter
a character other than whitespace. If an override hides a Firebase value,
you can still choose **Use Firebase value** without typing anything.
Use **Back** on iOS or **Cancel** on Android to discard the draft, or **Save**
to apply the override. The list keeps your filter. Clear the search to
see **Clear all overrides** when any are set. Confirming removes the saved
and in-memory overrides and keeps the activated Firebase values. An iOS
factory reset also clears the overrides before fetching configuration again.

The CLI enables materials locally for Pocket and
`truapi-host materials resolve` without contacting Firebase. See
[RUNTIME.md](rust/crates/truapi/RUNTIME.md#remote-config-values).

### Trinity stack descriptors

A stack descriptor describes one deployment of chains and services, as
[RFC: Trinity stack descriptor](docs/rfcs/trinity-stack-descriptor.md) defines it. The
[`trinity-stack`](rust/crates/trinity-stack) crate holds every rule a reader applies and the
conformance vectors. The plan for it and the tools on top of it is in
[docs/design/trinity-stack-library.md](docs/design/trinity-stack-library.md).

The core takes all of its chain configuration from one stack, and fetches newer copies of its descriptor through the
host while it runs. See [RUNTIME.md](rust/crates/truapi/RUNTIME.md#stack).

### Wire debugger

[`@parity/truapi-debugger`](js/packages/truapi-debugger) is the consumer for the
payload-blind frame tap in `truapi`. The core streams raw SCALE frames out
of two choke points; the debugger correlates them into per-operation traces,
decodes envelopes and values behind a `TRUAPI_WIRE_SCHEMA_HASH` match, and renders
them through one of two mounts:

- `startDebugServer(...)` is a standalone Bun WS+HTTP server on `127.0.0.1:9231`
  that hosts dial into, so frames from any host reach one inspector.
- `createInAppDebugger(...)` mounts the same engine inside the host page, with no
  server and no dial.

All decoding lives in this package; `@parity/truapi` has no debug seam. Its
[README](js/packages/truapi-debugger/README.md) carries the endpoint list and the
per-host enablement recipe.

`make debugger` brings up the inspector on `:9231` alongside a dot.li host and the
playground. It builds the host with `NODE_ENV=development` on purpose: the dial
sits behind `import.meta.env.DEV`, which a production bundle replaces with `false`,
so `make dev` leaves the board empty with no error.

## How it works

A product calls `@parity/truapi`, which encodes each call as a SCALE frame and sends it to the Rust core. In a browser, `@parity/truapi-host` runs the core as WASM in a Worker and passes it the frames over a `MessagePort`. The iOS and Android apps open a localhost WebSocket bridge in the core for the product's WebView to connect to, and implement the core's platform callbacks through UniFFI. The `truapi-host` CLI links the core and takes frames over a WebSocket. Each host supplies the core's chain connections: dotli and the CLI through `truapi-provider`, the phone apps through their own WebSocket clients.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/truapi-architecture-dark.svg">
  <img alt="A product calls @parity/truapi, which sends frames to the truapi core: over a MessagePort to @parity/truapi-host in the browser, over a localhost WebSocket from a WebView in the iOS and Android apps, and over a WebSocket to the truapi-host CLI. The core takes its chain configuration from a Trinity stack descriptor and runs ring-VRF operations through truapi-verifiable. dotli and the CLI reach chains through truapi-provider, and the iOS and Android apps use their own WebSocket clients. truapi-codegen generates the TypeScript client." src="docs/assets/truapi-architecture-light.svg">
</picture>

Inside the core, `ProductRuntime` hands each frame to the dispatcher, which routes it to a typed handler in `ProductRuntimeHost`. The handlers call the host roles, NFT purses and `ChainRuntime`. The red boxes are the platform callbacks a host implements: UI prompts, storage, the `ChainProvider` JSON-RPC connection, host services, `OptionalPlatform` and payments.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/truapi-core-dark.svg">
  <img alt="Product frames reach ProductRuntime through the WASM or localhost WebSocket bridge, or directly from the CLI's frame server. The dispatcher routes each call to ProductRuntimeHost, which hands it to host roles, NFT purses or ChainRuntime. Red boxes are the platform callbacks the host implements: UI prompts, storage, the ChainProvider JSON-RPC connection, host services, OptionalPlatform and payments." src="docs/assets/truapi-core-light.svg">
</picture>

1. The protocol is defined as Rust traits in [`rust/crates/truapi/`](rust/crates/truapi/), with each trait tagged `#[wire_trait(id = N)]` and each method tagged `#[wire(id = N)]` for a stable byte-level `(trait, method)` dispatch table. Every method's doc comment must carry a ` ```ts ` example, which codegen extracts into the playground's EXAMPLE tab; the build fails if any method is missing one.
2. `truapi-codegen` reads rustdoc JSON for that crate and generates the TypeScript client under git-ignored paths in `js/packages/truapi/`, the Rust host dispatcher, and the transport-neutral `no_std` Rust client, which exports typed method markers plus complete App, Widget, Worker, and Worker-only catalogs from the same wire schema. The client keeps historical payload codecs only for wire versions its methods send or receive. Host callbacks use the latest protocol payloads.
3. Higher-level SDKs wrap the typed client; the transport encodes SCALE frames and ships them over WebSocket, `MessagePort`, or `postMessage` in iframe mode to the host.
4. The host decodes the frame and dispatches to the matching trait method. Runtime handlers execute inside `version(request).exec(...)` using `latest` payloads. The helper converts responses, subscription items, and domain errors to the request version, including early failures and subscription interruptions, before the host encodes and sends them.

Methods marked `#[wire(host_initiated, id = N)]` run in the other direction. An
`async fn` returning `Result` generates an asynchronous Rust caller and a TypeScript
`onMethod` handler returning a typed result, carried by a one-item subscription.
A method returning `Subscription` generates a streaming handler. See the
[client handler contract](js/packages/truapi/README.md#host-initiated-requests).

Wire ids are append-only per trait: a trait id is never reassigned and a method id is never renumbered or reused within its trait, so deployed products stay compatible across protocol revisions. New methods take the next free method ids in their own trait and leave every other trait untouched. Trait 255 is permanently reserved for a correlated protocol error, allowing either peer to reject API messages introduced after it was released instead of leaving the caller pending.

Rust embedders use `truapi::Spawner::new(handle)` with a Tokio runtime handle on native targets and `truapi::Spawner::default()` on WASM. Shared core code schedules background work with `spawner.spawn(async move { ... })`, which dispatches to the platform executor. The native runtime must remain alive to run its tasks; submissions after shutdown are cancelled.

## Develop

Common tasks are wrapped in the top-level `Makefile`. Run `make help` for the full list.

```bash
make setup    # submodules + JS dependencies
make build    # Rust workspace + TypeScript client + @parity/truapi-host
make test     # Rust + TypeScript client + @parity/truapi-host tests
make check    # full suite: build, fmt, clippy, test, TS tests, playground build + lint
make wasm     # rebuild truapi WASM artifacts under js/packages/truapi-host/dist/wasm/
```

CI regenerates the shared bindings before building and testing both npm packages, so generated client and host callback
changes are checked together.

CLI transcript tests share process-wide UI output. Match captured events by
request identity rather than queue position: other tests may emit unrelated
logs through the installed UI while the suite runs in parallel.

CI and `make check` enforce Rust formatting, including the runtime module tree, and Prettier formatting for the JS host package. Run `make fmt` and `npm run format --prefix js/packages/truapi-host` to apply the same rules locally. Use `make fmt-check` or `format:check` for the JS package to check without writing. Rust uses the nightly in `nightly-toolchain` and the [Polkadot SDK formatting rules](https://github.com/paritytech/polkadot-sdk/blob/master/.rustfmt.toml) with edition 2024.

Rust linting treats correctness and complexity diagnostics as errors, and public Rust items must have documentation.

Rust runtime tests live beside their components; [native binding tests](rust/crates/truapi/src/native/tests.rs) exercise the exported host API. Unit tests schedule tasks with the `#[cfg(test)]` helpers in [`spawner.rs`](rust/crates/truapi/src/spawner.rs). Integration tests in `rust/crates/truapi/tests/` share platform and spawner helpers, while frame recording stays with the wire-shape tests that use it.
Contract response fixtures encode the Revive result structs, re-exported only in test builds.
Run the crate's runtime integration tests with `cargo test -p truapi --features mock`;
their product fixtures use `ProductId::for_test` from that feature.
Product ID and link parsing rules are tested in Rust. Native ProductId tests
cover serialization, persistence and host integration.

Rust helpers retain typed errors for pairing, dotNS lookups, and allowance renewal. Shared `From` conversions support `?`, and dotNS diagnostics render each cause once. CLI filesystem and session errors retain concrete causes and their operation or path. Pairing failures sent to another host contain a public reason, including allowance exhaustion; local paths and detailed causes remain in the signing host's diagnostics.

The runtime's shared RPC fixture matches scripted replies against requests on the same connection, since request IDs can repeat across connections. Its platform-wide request log records all connections for assertions.

The native `truapi-host` utility runs pairing and signing hosts against the real
SSO transport for local end-to-end work. See [Install the CLI](#install-the-cli)
to get it, and the [`truapi-host-cli` guide](rust/crates/truapi-host-cli/README.md)
for its commands and controls.

CLI reserved identities follow the selected network's dotNS suffix. Old account and pairing stores are left unused as
the CLI starts fresh under its [versioned state directory](rust/crates/truapi-host-cli/README.md#state-directory).

`scripts/battery.sh` drives that CLI from source over every code-generated example and writes both committed
compatibility reports: `explorer/diagnosis-reports/spa/signing-host-cli.md` from a direct signing-host run, and
`spa/pairing-host-cli.md` from a pairing host that the script pairs with a signing host it starts itself.

```bash
scripts/battery.sh                  # both phases
scripts/battery.sh --signing-host   # direct phase only
scripts/battery.sh --pairing-host   # paired phase only
make e2e-signing-cli                # same direct signing-host phase
make e2e-pairing-cli                # same paired pairing-host phase
make e2e-chat-cli                   # chat content screening against a chat signing-host
make e2e-pocket-cli                 # Pocket protocol check against a Pocket signing-host
make e2e-funding-cli                # funding requests and statuses against a scripted funding host
make e2e-cli-backends               # the phases above and the dev diagnosis on rpc and light-client
```

`make e2e-cli-backends` (`scripts/cli-backends-e2e.ts`) runs the signing and
pairing phases and the `dev` playground diagnosis once per chain backend, then
checks the CLI's routing rules and the live chain tests. It fails when a Chain,
Statement Store or Preimage example fails on either backend or the two disagree.
`SESSION=<name>` creates or selects the signing session; reports land in
`target/cli-backends/`.

The Pocket phase runs its product as a Worker execution, the only execution
Pocket is served to. It seeds the CLI's in-memory Pocket host from
`TRUAPI_POCKET_CARDS` (`loyalty,humanity:privileged`), which is what makes one
card removable and one privileged, and records every removal it is asked for in
the transcript named by `TRUAPI_POCKET_LOG`. As the product connects, the host
renders each card, resolves the materials of every face, reports each fallback
to the product and records each result in the same transcript. The cases read that transcript, so
a pass means the host and the product agree on what happened rather than
resting on the product's word. The report lands at
`explorer/diagnosis-reports/pocket/signing-host-cli.md` and feeds the explorer's
Pocket compatibility matrix.

`contacts.usernames` serves only the game product, `dim2` on every network,
and answers `Unsupported` to any other. While nobody is signed in, the game
product gets a domain error with the reason `No active session`. The battery
runs as another product, so its generated example accepts `Unsupported`. The
CLI hosts list the names of their configured contacts, and the `truapi`
runtime tests cover the product gate, a host that lists nothing, and host
failures.

`Game` (`remind_next_game`, `cancel_next_game`) serves only the game product,
`dim2` on every network, and answers `Unsupported` to any other. The battery
runs as another product, so it skips the `Game` service, and so does the
playground's Diagnosis, since dot.li serves no `Game` surface. Both CLI host
roles still install an in-memory `CliGameHost` that never rings anything and
answers every permission `NotAsked`. A version 2 `remind_next_game` success
lists the alarm, notifications and the calendar as `Granted`, `Refused` or
`NotAsked`, and a version 1 caller gets an empty success. The Android and iOS
hosts ask on every schedule for the permission that delivers the reminder and
then for the calendar, and fail the call as a host failure, dropping the
reminder the product held, when either is refused: `alarms are turned off` on
Android and on iOS 26.1 and later, `notifications are not allowed` on Android
and on earlier iOS, and `calendar access is turned off` on both. Android fails
with `the app is not open to ask for alarms` when it cannot show the exact
alarm prompt. The `truapi` runtime tests cover the product gate, the start-time check, a call
withdrawn before it reaches the host, the absence of any permission prompt, the
reply in each version, and host failures. Both hosts keep their reminder steps
on the device, since a step that records normal progress carries no severity
and so can never be named in the core's marker table.

On iOS a product notification leaves the device only through the core's marker
table. A booking that failed on the store or the system is
`truapi.product_notification.not_scheduled` at error, and one refused at the
slot limit is `truapi.product_notification.limit_reached` at warning. Each
carries only the keys the table declares for it, which is where their names,
their levels and their grouping are settled. The steps of a booking that went
normally stay on the device, as do the iOS host's own chain and session lines,
so nothing a provider or an operating system wrote leaves with them.

iOS hosts report a product's payments through the table as well. A payment
that ended in a failed status is `truapi.product_payment.failed` at warning,
carrying the product alone: the engine's reason is a sentence it built, and
some of its sites pass a system error's own description, so nothing names it.
A payment or a top up the host has no case for is
`truapi.product_payment.request_failed` at error, carrying the product, which
of the two was asked for, and the type behind the failure. A refusal the host
does have a case for reaches the product as that case and reports nothing. A
stream a product reads payment state from is
`truapi.product_payment.stream_failed` at warning, carrying which stream it
was, the type behind the failure, and the product where the stream was scoped
to one, which the balance stream is not.

On Android a product notification leaves the device only through the core's
marker table. A booking that broke is
`truapi.product_notification.not_scheduled` at error, and one refused at the
slot limit is `truapi.product_notification.limit_reached` at warning. A
booking breaks when its new id is already taken, when the system refuses its
alarm, or when the store fails to read the bookings or to save this one. Each
marker carries only the keys the table declares for it, which is where their
names, their levels and their grouping are settled. The steps of a booking
that went normally stay on the device, as do the Android host's own chain and
session lines, so nothing a provider or an operating system wrote leaves with
them.

Android hosts report a product's payments through the table as well. A payment
that ended in a failed status is `truapi.product_payment.failed` at warning,
carrying the product and which of the host's own failure constants it stopped
on. A payment or a top up the host has no case for is
`truapi.product_payment.request_failed` at error, carrying the product, which
of the two was asked for, and what the host named the failure. A refusal the
host does have a case for reaches the product as that case and reports
nothing. A stream a product reads payment state from is
`truapi.product_payment.stream_failed` at warning, carrying which stream it
was, what the host named the failure, and the product where the stream was
scoped to one, which the balance stream is not.

On iOS every issue carries a trail of the exported markers raised before it,
which is the only thing the reporting backend attaches to an event, so a
crash that arrives with a stack trace and nothing else is read by what came
before it. A marker is on the trail under the name the table gave it, at the
level it declared, with the attributes that entry declares and nothing else,
so the trail says what the core and the host were doing without carrying
anything a provider, a product, a peer or an operating system wrote. The
automatic sources stay off and a gate admits that one shape, which is what
holds if a source is turned back on. The trail keeps the newest hundred
markers, and a marker raised again with the same attributes takes no new
place, so one raised in a loop cannot stand in for everything before it. A
core line carrying free text goes on no trail, since no table entry declared
what it holds.

`Scanner` (`scan`) opens the host's own QR and barcode viewfinder (RFC
"Host-drawn scanner"). The Android app draws it. Both CLI host roles answer
it from `TRUAPI_SCAN_TEXT`, or with a dismissal when it is unset, so the
battery runs it. The playground's
Diagnosis skips it, since dot.li has no viewfinder and answers `Unsupported`.

`Honour` (`vote`, `clear`, `statusSubscribe`) casts or clears the user's Honour vote on a subject with the personhood key (RFC "Honour vote"). The device with the key shows the sheet, built from the user's points on the People chain, then submits the transaction through the durable engine. `statusSubscribe` reports each status of the product's latest vote or clear on a subject and ends after `None`, `Done` or `Failed`. The host queries the status again every second until the vote or clear is in a block, then every 6 seconds until it is finalized. `InBlock` carries the block's hash and number, so a product can read the subject's score at that block. In TypeScript the number is a `bigint`, which `JSON.stringify` rejects. A paired host forwards all three calls to the device with the key. The battery and the playground's Diagnosis skip the service, since a vote is a real vote on chain.

To run the playground locally in a plain browser tab, against a signing host on
your own machine:

```bash
cd playground
truapi-host dev -- yarn dev
```

`truapi-host dev` starts a signing host on `127.0.0.1:9955`, waits for its signer, then runs the wrapped command with
the host already live. The product reaches it through a development-only `<script>` tag:

```jsx
{process.env.NODE_ENV === "development" && (
  <script src="http://127.0.0.1:9955/bootstrap.js" />
)}
```

The host serves that script itself, with no imports or environment variables
needed. It installs the shared host transport and browser container before
product code runs. Keep the tag before application scripts, without `async` or
`defer`. SDK calls and permission checks share one connection. Each product
encodes its frames with its own `@parity/truapi`, and its client survives
reconnects. What the lost connection carried fails with `ConnectionResetError`.
A visible page retries a failed reconnect after 250 ms, 1 s and 4 s; after that, the next API
call or return to a visible page tries again.
On iOS the host rebinds its localhost listener on the same port each time the app
returns to the foreground, since the system reclaims a suspended app's listening socket.
On every platform the bridge also rebinds the port itself when its listening socket is destroyed,
pausing between failed attempts instead of retrying in a tight loop; other accept errors keep the port.
When WebKit loses its networking process, every MessagePort a page already holds stops
delivering; the container detects this after a disconnect and reloads the page.
On Android, a product whose WebView renderer dies reloads in a fresh WebView with the same
bootstrap. If a worker's renderer dies, the Rust core restarts the worker while it has claims.
Chat and Pocket open their renders on the replacement immediately, even during a retry delay.
The container routes fetch, XHR and WebSocket permission checks to Rust.
WebRTC and camera/microphone access use the same live permission checks.
`/script` shares these wrappers for the APIs available in Bun. CLI permission
checks support development testing; product code can deliberately bypass them.
Native hosts retain their separate authorization protection. TCP frame
connections are accepted only from loopback peers, and browser WebSocket
origins must also name localhost or a loopback IP. WebSocket is not subject to
CORS, and confirmations here are auto-approved.

The CLI owns the wrapped command's process group on Unix. On shutdown it sends SIGTERM to the group, waits up to five
seconds, then sends SIGKILL if a descendant still remains. This prevents a package-manager child from keeping a
development port open. A natural child exit keeps its status, while SIGINT or SIGTERM cleanup exits with status 130.

A host that should outlive the dev server, or one whose confirmations you want to approve by hand in its terminal UI, is
the existing command with your dev server started separately:

```bash
truapi-host signing-host --frame-listen 127.0.0.1:9955 --product-id localhost:3000
```

To run the playground inside a real host instead, start it with `yarn dev` and open `https://dot.li/localhost:3000` in
the Polkadot Desktop Host. See [`playground/README.md`](playground/README.md) for deployment.

### Bundle size

The `Bundle size` CI job builds the packages and runs
[`.github/actions/bundle-size`](.github/actions/bundle-size/action.yml) on them.
The action's `assets` input lists the groups it measures (raw, gzip and
brotli): the wasm-pack output of the Rust crates (the `@parity/truapi-host` web
bundle and `@parity/truapi-provider`) and the compiled TypeScript of
`@parity/truapi` and `@parity/truapi-host`, without
the test host behind `@parity/truapi-host/testing`. A push to `main` stores the
measurement as the baseline, and every pull request gets one comment comparing
with it. A size change never fails the job. To see the same report locally,
build the assets and pass the job's `assets` list to the script:

```bash
make wasm
npm run build --prefix js/packages/truapi-host
node scripts/bundle-size.mjs --assets "<the job's list>" [--baseline <snapshot.json>]
```

### Refreshing a vendored host tree

The host trees under `hosts/` are snapshots of the repositories they were imported from, and those repositories keep
moving. `hosts/imports.json` records where each tree came from and at which revision.

```bash
scripts/refresh-host-import.sh status ios     # how far behind, and what differs
scripts/refresh-host-import.sh refresh ios    # take the new tree, re-apply adaptations
```

Changes move one way, from the source into this tree. A change made here is not
sent back: the source is upstream of this repository, not a peer.

`refresh` replaces the tree with the source's, re-applies this repository's
adaptations on top as a three-way patch, then compares every path against the
source by blob hash in both directions. A difference no adaptation accounts for
is upstream work that was dropped; an adaptation that left no difference either
did not apply or has been adopted upstream.

A clean apply is staged for review. A conflicted one is left unmerged, so git refuses to commit it until someone decides
which side is right.

Drift is picked up on a schedule. `.github/workflows/backport-host.yml` opens a
pull request carrying a single `BACKPORT-<host>.md`, which names the range, the
pull requests in it, and what has to be done to finish the work. Completing that
pull request means running the command above and deleting the file.

### Working on the iOS host

`hosts/ios/` is the iOS app, and it resolves the core from this tree. The
core's bindings, xcframework and FFI headers are gitignored build outputs, so a
fresh clone cannot load the app's package graph until they exist. Generate them
once:

```bash
make ios-bootstrap
```

Then open `hosts/ios/polkadot-app.xcodeproj`. Rerun it after changing anything
the bindings are generated from, which is the `truapi` or `truapi-provider`
crates. `SIM_ONLY=1` halves it by skipping
the device slice, which is enough for Simulator but not for an archive.
`make ios-sim-run` builds the app for the simulator with the dev configuration
and launches it, bootstrapping first when the core is missing; see
[docs/local-app-builds.md](docs/local-app-builds.md) for the credentials it needs.

Because the app builds against the core in this tree, a core change that breaks
it fails here rather than at the next version bump. CI's `iOS app` job,
`ios-app.yml`, is part of `CI Status` and runs `build` and `test` on every pull
request touching the app or the crates its bindings come from;
`.github/hosts.json` names those inputs. A pull request that changes only those
crates skips both when main already passed the tests against the same bindings.
Pull requests from forks and from Dependabot skip it, since the Macs are shared
and Dependabot runs get no secrets, and so does the merge queue. So do drafts and
pull requests into another pull request's branch, which run it once they are
ready and target main or a release branch. `on-label.yml` runs it before then
for a pull request labelled `ci:ios-tests`, outside `CI Status`. A pull request
retargeted to main when its base merges keeps its earlier result until it is
pushed, or closed and reopened. A push to main that touches those inputs runs
the same suite through `ios-main.yml`, outside `CI Status`, and publishes the
core pull requests reuse. `preview` is
macOS time no check needs, so `on-label.yml` builds it once the pull request is
labelled `ci:ios-simulator`. The same workflow's
`TrUAPIHost package (Swift + WebKit)` job compiles the TrUAPIHost and
TrUAPIProvider packages against the core the app jobs share, on a pull request
touching their inputs, which the `swift` package in `.github/hosts.json` names,
and runs their network permission tests. Like the rest of the iOS app it skips
fork, Dependabot, draft and stacked pull requests and the merge queue. The first
time a pull request touches the iOS or Android app, `build-label-hint.yml` comments with
the labels that build it: `ci:ios-simulator`, `ci:ios-device` and
`ci:android-device`.

- `build`, a DevCI compile, failing on any build warning the committed baseline
  does not already have
- `test`, the [unit test suite](hosts/ios/polkadot-appTests/)
- `preview`, an installable simulator `.app` attached to the run, stamped with
  the commit it came from in `TrUAPICommit`

The `iOS SwiftLint` job, also part of `CI Status`, lints the app tree on ubuntu
and fails on any SwiftLint error, and on any warning the committed baseline
does not list. It runs on pull requests whose changes can affect the app and in
the merge queue, where it catches two pull requests that each pass but break a
rule together, such as a file's length.

Pull requests that build the app carry a comment linking the build for its head
commit, updated in place as the branch moves. To run one:

```bash
gh run download <run-id> --name simulator-preview-<short-sha>
unzip polkadot-app-*.app.zip
xcrun simctl install booted polkadot-app.app
xcrun simctl launch booted io.parity.polkadotapp.develop
```

It is an arm64 simulator slice, so it needs an Apple Silicon Mac and cannot be installed on a device.

### A product from your Mac on a phone

Debug builds of both apps open a product from a development server on your Mac,
on the simulator, the emulator or a phone, without a deploy. See
[docs/dev-server-on-a-phone.md](docs/dev-server-on-a-phone.md).

### A build that installs on a phone

Label a pull request `ci:ios-device` and `ios-device-preview.yml` produces a
signed ad-hoc archive attached to the run, named for the commit it was built
from. It uploads nowhere: not to Apple, not to any distribution service.

The commit is stamped into the app before the build rather than after, because editing a signed bundle invalidates its
signature and the archive would then refuse to install. The job checks the stamp survived and that every seal in the
bundle, including the nested extension, still validates.

Installing it needs the device's UDID in the ad-hoc provisioning profile, which is Apple bookkeeping rather than CI. The
workflows that register a device and regenerate the profile are held until the cutover, tracked on #764; the device
preview itself is tracked on #681.

### Trying the app on Xcode 27

The app builds with Xcode 26.4.1. Building with Xcode 27 turns on support for
screens the UI is not ready for yet, so one runner carries Xcode 27 under its
own `parity-macos-xcode27` label and nothing runs there unless asked.

Label a pull request `ci:ios-xcode27` to run the app's tests and the
TrUAPIHost package check with Xcode 27, and to attach a signed device build
made with it. The device build installs like the one above, onto a registered
phone, and its comment says it was built with Xcode 27. It has the same
bundle id as the other device build, so installing either replaces the one
already on the phone, and nothing in the app says which Xcode built it. The
warnings the build
produces are attached to the run rather than checked against the baseline,
which is Xcode 26's. With one runner, each push cancels the pull request's
previous run.

### An Android build that installs on a phone

Label a pull request `ci:android-device` and `android-device-preview.yml`
attaches an installable APK to the run. Android needs no provisioning, so it
installs on any phone rather than only on registered devices, and it is signed
with the shared develop key so a new build replaces the last one rather than
asking to be uninstalled first.

It builds the flavour that ships. The other one substitutes stubs for Google auth, Firebase auth, push and backup, so a
preview built from it cannot sign in. A pull request opened from a fork cannot reach the configuration and signing key
this needs, and is told so rather than handed a build that misleads. Push the branch to this repository to get one.

Every Gradle build in the repository, the vendored Android app included,
resolves Maven Central through Google's mirror of it in place of Central.
Maven Central rate limits by IP and hosted runners share theirs, so direct
requests are refused with a 429 often enough to fail builds. The mirror is
declared in each `settings.gradle.kts`, so local and CI builds resolve the same
way.

### The iOS nightly

`ios-nightly-prepare.yml` runs at 20:00 UTC when main has moved since the last
night whose run succeeded, and on dispatch by someone in `IOS_SIGNING_ACTORS`.
One run is the whole night: it prepares the build, fetches the core main
published for the same inputs or builds it once, then uploads to TestFlight,
publishes the simulator `.app` as a prerelease and runs the host-playground e2e
from that core, all from one commit, and announces the night once. Once
TestFlight has the build, `ios-nightly-adhoc.yml` signs the same build ad-hoc
under the develop bundle id and puts it on the download page, whose
link the announcement carries. A failed leg
is re-run in place with "Re-run failed jobs"; the TestFlight upload re-runs only
for someone in the same list. A re-run never announces the night a second
time. A re-run reuses the night's build number, so once an upload has reached
App Store Connect a failed TestFlight leg needs a new night instead.

### Android builds that reach testers

Two workflows deliver through Firebase App Distribution, which reaches a named
tester group. The nightly also attaches its APKs to a public GitHub prerelease,
so anything built into a nightly is public.

`android-nightly.yml` runs daily at 22:00 UTC, two hours after the iOS
nightly starts, so the two never overlap. It publishes both flavours on a
GitHub prerelease, `app-gp-nightly.apk` and `app-vanilla-nightly.apk` (without
Google Play services), and sends the gp one to Firebase App Distribution.
Every run on `main` also refreshes the `nightly-android` release, so the latest
build always downloads from the same two links:
`https://github.com/paritytech/trinity-user-agents/releases/download/nightly-android/app-gp-nightly.apk`
and the same path ending in `app-vanilla-nightly.apk`.
The gp APK is also listed on the download page.
Each announcement links both APKs and the download page, and lists the pull
requests the build carries, with breaking changes, the titles carrying `!`,
listed first and marked `Breaking:`. A re-run never announces the night a second time. Both nightlies skip a scheduled night
when `main` has not moved past what their last successful run built. `android-debug-distribution.yml` runs
on every push to `main`, and answers what `main` does right now. It builds the
pushed commit, the one that landed. A push rather than the pull request's merge
event, because the Firebase identity is bound to `main`, and a pull request
event's token never matches that binding. A manual run of either with
`deliver` off builds and checks any branch without sending it to testers or
publishing it.

Both authenticate by federation. The run proves its identity with its OIDC token and receives a short lived credential,
so no long lived key for that project is stored here. Both check the delivery target before building, since an hour is
an expensive place to discover a renamed tester group. That check cannot prove the upload will be permitted: listing
groups is available to a role that cannot write, and only an upload proves an upload.

Both verify the certificate that signed the APK rather than only that one did, because a rotated keystore otherwise
produces a build every tester's device rejects on install, behind a green run.

Release distribution stays in the app repository. It signs with a release keystore this repository does not hold.

#### What they read

Secrets: `GOOGLE_SERVICES_JSON_BASE64`, `CI_GITHUB_KEYSTORE_KEY_FILE`,
`CI_KEYSTORE_PASS`, `CI_KEYSTORE_KEY_ALIAS`, `CI_KEYSTORE_KEY_PASS`,
`FIRESTORE_DATABASE_ID`, `GOOGLE_OAUTH_ID`, `GOOGLE_PROJECT_ID`,
`NIGHTLY_FUNDING_MNEMONIC`, `SENTRY_DSN_ANDROID`, `ANDROID_FIREBASE_NIGHTLY_APP_ID`,
`ANDROID_FIREBASE_APP_ID`, `GCP_WORKLOAD_IDENTITY_PROVIDER`,
`GCP_SERVICE_ACCOUNT`.

Variables: `APPLICATION_ID`, `APPLICATION_NAME`, `CURRENCY_SYMBOL`,
`LOG_COLLECTION_EMAIL`, `PRIVACY_POLICY_URL`, `TERMS_OF_USE_URL`,
`SENTRY_ORG`, `SENTRY_PROJECT`, `GAME_RESULTS_FALLBACK_URL`,
`REFERRAL_WEB_HOST`, `CONTACT_EMAIL`, `ANDROID_FIREBASE_GROUP`,
`ANDROID_FIREBASE_DEBUG_GROUP`, `PASSKEY_RP_ID`, and optionally `IOS_BUNDLE_ID`, the iOS app's
bundle id the Android app names as the APNs topic for chat pushes to iOS
contacts. It defaults to `io.parity.polkadotapp`, matching the iOS nightly;
debug builds append `.develop` and safetynet `.safety`, as the iOS builds do.

`GOOGLE_PROJECT_ID` carries an `L` suffix. It is interpolated into a Java `long` literal, and a twelve digit project
number overflows an `int` without one. Everything the app needs at runtime beyond these comes from Firebase Remote
Config, keyed on an `environment` signal the build sets.

`PASSKEY_RP_ID` is the domain the gp builds create wallet passkeys on, `paseo.li`, whose
`assetlinks.json` trusts the nightly, debug and safetynet ids signed with the develop key.
Changing it strands every passkey wallet whose recovery phrase was not written down.

### Instrumented tests

`android-instrumented-tests.yml` boots an emulator and runs the app module's
connected tests. It starts from the `ci:android-emulator-tests` label rather
than from every commit, because the runner is macOS and a cold emulator costs
minutes before the first assertion. `workflow_dispatch` runs it without a pull
request to carry the label.

It is not part of the required set, so a red run reports rather than blocks.

### Credentials, checked before a release needs them

Certificates, provisioning profiles and store keys expire, and a release is the most expensive place to discover it.
`validate-signing-credentials.yml` runs on weekday mornings, authenticates each platform, and proves the credential is
live without building or publishing: Android reuses the delivery check the nightly runs before it builds, and iOS reads
one page of applications through the store key then fetches the signing material read only.

Each job removes what it materialised, and the last verdict is carried into the pull request summary, so it is visible
before someone starts a release rather than after. A workflow that has never run reports as never run, not as healthy.

### Chat diagnosis on Android

`make android-chat-playground-run` runs the TrUAPI Playground worker against the
shared core inside a headless emulator, and writes its report to
`playground/test-results/android-chat/diagnosis-report.md`:

```bash
cd hosts/android && ./gradlew :app:assembleVanillaDebug && cd -
make android-chat-playground-run
```

Prerequisites:

- an Android SDK on `ANDROID_HOME`, with the `truapi-chat-e2e` AVD created
- the Rust Android targets (`make android-jni`, which needs `cargo-ndk` and the NDK)
- a `python` on `PATH`, which the rust-android-gradle linker wrapper shells out to
- a stub `hosts/android/app/google-services.json`
- a debug keystore configured in `hosts/android/local.properties`
- the debug `applicationId` `com.example.polkadot.debug`; a fork that renames it
  must pass `TRUAPI_ANDROID_E2E_PACKAGE`

The `TRUAPI_ANDROID_E2E_*` environment variables override every default
(device, APK, product, room, message, username, URL, report path).

The public `host-playground` test list runs inside the native host apps; see [e2e/host-playground/README.md](e2e/host-playground/README.md). The same workflow then drives each app's own screens with the Maestro flows in [e2e/native-ui/README.md](e2e/native-ui/README.md).

## Regenerate the TypeScript client

When the Rust trait surface changes:

```bash
make codegen      # regenerate the TS client and refresh the playground snapshot
make playground   # rebuild the playground against the refreshed snapshot
```

This repopulates the ignored generated TS under `js/packages/truapi/`, including the playground metadata. `make dev` and
`make e2e-dotli` run this generation step unconditionally before starting their local stacks. The full `make e2e-dotli`
diagnosis builds and launches the local `truapi-host signing-host` CLI to answer dotli's pairing QR and auto-approve
remote signing requests. It does not require the external signer-bot service. When `HOST_CLI_SIGNER_MNEMONIC` is absent,
the CLI manages a reusable isolated test identity under `.e2e-dotli/`. Set `E2E_DOTLI_SIGNING_HOST_BASE_PATH` to use a
different state directory while debugging.

## Protocol versions

- **v0.1**: initial protocol version.
- **v0.2**: See [`docs/design/releases/v0.2.md`](docs/design/releases/v0.2.md) for the rationale behind each change.
- **v0.3**: current protocol version.

If a product sends a request in a newer version than the host knows, the
call fails with `Unsupported`. See
[Request versions](docs/design/truapi-protocol.md#request-versions).

## Deploy

Pushes to `main` build and deploy:

- The playground to the dotNS label [`truapi-playground`](https://truapi-playground.paseo.li/), live as `truapi-playground.paseo`, via [`.github/workflows/deploy-playground.yml`](.github/workflows/deploy-playground.yml).
- The Rust API docs to [https://paritytech.github.io/trinity-user-agents](https://paritytech.github.io/trinity-user-agents) via [`.github/workflows/deploy-docs.yml`](.github/workflows/deploy-docs.yml).

## Release

See [`docs/RELEASE_PROCESS.md`](docs/RELEASE_PROCESS.md) for how to ship
`@parity/truapi` and `@parity/truapi-host` to npm, and the iOS host and
Android host artifacts alongside them. The `Release PR` workflow opens and updates a release PR with the changesets on `main` applied, and merging it publishes them. A release also opens a bump issue on each
repository listed in [`.github/consumers.json`](.github/consumers.json) that pins
one of the published packages.

CI requires changesets for published build inputs and rejects version bumps with unconsumed changesets, including in the
merge queue. The daily `Registry drift` workflow reports manifest versions missing from npm; see the release guide for
opt-outs and recovery.

## Contributing

See [`CONTRIBUTING.md`](CONTRIBUTING.md) for issue reports, feature proposals, and the RFC process.

## License

Original project code retains its [MIT license](./LICENSE). The Coinage extraction and native Chat integration include
AGPL-3.0-only code; the combined signing runtime, CLI and distributed Host WASM are **not MIT-only**. See
[the complete AGPL license](./LICENSE-AGPL-3.0) and [Coinage provenance](./rust/crates/truapi-coinage/NOTICE).
Distributors and network operators must provide the applicable Corresponding Source, including local modifications and
build instructions. This does not relicense upstream AGPL code as MIT.
