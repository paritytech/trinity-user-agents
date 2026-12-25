# TrUAPI iOS host adapter

_Thin Swift shell over the Rust TrUAPI core (UniFFI). Wire decoding, request routing, and subscription lifecycle stay in
the Rust core; products connect through the localhost WebSocket bridge._

The package lives in the truapi repo next to the Rust core it wraps. `Package.swift` sits at the **repo root** (SPM
requires that for git-URL dependencies), with all target paths pointing into `ios/truapi-host/`; the build scripts
regenerate those target paths from this repo's workspace, because none of them are committed.

## What this package is for

The `TrUAPIHost` SPM package an iOS host app imports directly. It carries:

- [`Sources/TrUAPIHost/TrUAPIHost.swift`](Sources/TrUAPIHost/TrUAPIHost.swift) — the hand-written shell: `TrUAPIHostRuntime`, `TrUAPIProductExecution`, their configuration and bridge protocols, and `LocalhostBridgeBootstrap`.
- [`Sources/TrUAPIHost/ProductScripts.swift`](Sources/TrUAPIHost/ProductScripts.swift) registers the shared container in every frame. Fetch, XHR and remote WebSockets ask Rust directly through the existing private bridge.
- the Rust core as a binary target — a GitHub release asset by default (`publishedBinaryURL` in the root `Package.swift`), or the locally built `Binaries/truapi_server.xcframework` when `useLocalBinary` is flipped to true.
- `Sources/TrUAPIHost/truapi.swift` and `Sources/truapiFFI/include/` — the generated UniFFI bindings.
- [`js/container/`](../../js/container) — the TS lockdown container; built into `Sources/TrUAPIHost/Resources/truapi-container.js` and exposed via `ContainerScriptBundle.load()`.
- `Tests/` contains WS-bridge and WebKit network tests that boot the real Rust core.
- `TestHost/` provides the UIKit app and XcodeGen project for simulator tests.

The generated bindings, the container bundle and the xcframework are all **gitignored** build outputs, so a fresh
checkout has no Swift sources for the package's targets. Run `rebuild.sh` before opening it. The xcframework is
additionally distributed as a GitHub release asset. Two scripts split the lifecycle:

```bash
./scripts/rebuild.sh            # regenerate xcframework + bindings + container
                                # from this repo (make xcframework at the root)
./scripts/publish.sh <version>  # zip the built xcframework, upload it to the
                                # "@parity/ios-host <version>" GitHub release,
                                # and point the root Package.swift at it
                                # (URL + checksum)
./scripts/tag-release.sh <version>
                                # commit the generated sources plus that
                                # manifest and tag it <version>: the tag a
                                # SwiftPM consumer resolves
```

A consumer pins the plain semver tag, not the `@parity/ios-host@<version>` one, which SwiftPM cannot see:

Product identifiers use `ProductId`, an immutable Swift value initialized through the Rust parser. Construct one with `try ProductId("chat.dot")`; use `rawValue` only at string serialization and display boundaries. `Codable` preserves the string wire format.

```swift
.package(url: "https://github.com/paritytech/trinity-user-agents", exact: "0.12.0")
```

`release-ios.yml` runs all three in order and clones and compiles the tag before pushing it. Run them by hand only as a
fallback.

When only the bindings need refreshing — a Rust surface change with no container or xcframework impact — skip the full
rebuild, which needs Xcode and the iOS targets:

```bash
# from the repo root
make uniffi && ./ios/truapi-host/scripts/sync-bindings.sh
```

Synchronization also removes generated Swift sources and FFI headers from the
former `truapi_server` and `truapi_platform` namespaces. Only the unified `truapi`
bindings belong in the package and its release tag. The binary asset remains
`truapi_server.xcframework`, and its Swift FFI module is `truapiFFI`.

CI's `iOS bindings (uniffi)` job runs the same two commands. With nothing
committed to diff against, what it gates is that bindgen still produces a
binding for every UniFFI-exposed type. It runs on Linux, so it never compiles
Swift.

The hand-written conformers in `TrUAPIHost.swift` and `Tests/` are covered by
the `TrUAPIHost package (Swift + WebKit)` job instead, which compiles the
package tests against the iOS core the app jobs share, built from the pull
request source or reused from main when its inputs match, and runs the network
permission suite in WKWebView. It runs on pull requests touching any input the
`swift` package in `.github/hosts.json` names, among them `ios/`,
`Package.swift`, `js/container/` and every crate the bindings are generated
from, which the list has to name explicitly, since a protocol change no longer
shows up as an `ios/` diff.
The Android host job compiles `TrUAPIHost.kt` against generated bindings;
CI's `iOS app` job, `ios-app.yml`, builds and tests the embedding app.

Run `rebuild.sh` after changing anything host-visible — the `NativeTrUApiHostRuntime` or `NativeProductExecution` methods, `HostCallbacks`, the native mirror types in `rust/crates/truapi/src/native*`, or `js/container/src` — to refresh your local build outputs. Nothing to commit: CI regenerates them. To publish from a release PR, add `@parity/ios-host <version>` to its `release:` title. After the release commit passes CI, the release workflow rebuilds and simulator-tests the XCFramework on macOS, uploads it, cuts the `<version>` tag, and opens the `Package.swift` follow-up pull request only after the asset is live. `publish.sh` remains available for an ad hoc manual release.

For local iteration without publishing, set `TRUAPI_USE_LOCAL_BINARY=1` so the root `Package.swift` builds against `Binaries/` directly.

The embedding app implements `HostBridge` (defined in `TrUAPIHost.swift`): navigation, push, permissions, auth state, scoped + core storage, chain JSON-RPC, confirmations, preimage, theme, and feature support. UI-decision callbacks are `async` and awaited by the Rust core. `HostCallbackAdapter` translates it to the UniFFI-generated `HostCallbacks` protocol; `TrUAPIHostRuntime` and each product execution retain their own adapter. Conform to `HostBridge` rather than to the generated protocol: its extension defaults the optional callbacks, so a newly added one does not break the build. Storage arrives as the `storage` and `coreStorage` sub-objects, which the adapter flattens.

The default `currentLocale` includes the system BCP 47 language tag and actual time-zone identifier. `localizeTimestamps` uses Foundation to format each instant in the requested language and zone, including historical daylight-saving offsets; grouping keys are always Gregorian `YYYY-MM-DD`. Product executions observe system locale and time-zone changes and remove those observers on close. Hosts with an in-app language picker override `currentLocale` and call `notifyLocaleChanged` when that selection changes, preserving the actual time zone. Direct users of generated callbacks must implement `localizeTimestamps`, either supplying a formatter or throwing `HostRejection.Rejected` when conversion is unavailable.

Ordinary notification taps use `HostBridge.activationEvents()` and
`acknowledgeActivation(sequence:)`, independently of background receiver enrollment.
The embedder persists a tap before opening or focusing the verified product and
returns a non-consuming, sequence-ordered batch of at most 32 events. Bind events
and exact, idempotent acknowledgements to the execution's verified product,
artifact, account and environment; an event sequence is not a notification id.
Do not change accounts or navigate an arbitrary URL from an OS payload. Neither
callback requests notification permission. Hosts without activation support
reject these callbacks explicitly.

Rebuild the Rust library, UniFFI bindings and Swift/Kotlin adapters together after
changing these callbacks. Successful binding generation on Linux does not verify
Swift compilation, OS notification presentation or physical-device APNs delivery.

## Integrating in an iOS app

Add the package as an SPM dependency and link the `TrUAPIHost` product into the app target:

```swift
.package(url: "https://github.com/paritytech/trinity-user-agents.git", exact: "0.12.0")
```

```swift
.product(name: "TrUAPIHost", package: "trinity-user-agents")
```

The release workflow publishes the asset under `@parity/ios-host@<version>`,
creates a bare `<version>` tag from a manifest containing its URL and checksum,
and builds that tag from a clean clone before pushing it. It also opens a
manifest PR to keep `main` current. SPM pins the resolved revision in the app's
`Package.resolved`; update it with File > Packages > Update in Xcode or
`xcodebuild -resolvePackageDependencies` after the tag is published.

`HostRuntimeConfig.stack` is required. It is the Trinity stack the build runs,
as a `BundledStack` of two byte arrays, each a file the build ships as is:

- `config` is the build config, a `*.build.json` file. It names the stack's
  link, the build's policy on reserved values and the ids the app keeps the
  stack's chains under, and the core reads them from it. `BuildConfig` in
  [build_config.rs](../../rust/crates/truapi/src/stack/build_config.rs) has the
  format, and `truapi-host stack verify --config` checks a config against its
  descriptor before a build ships them.
- `descriptor` is the descriptor copy the config names, byte for byte as
  served. When the config's link carries a key, the core verifies the copy
  under it. Only a config that does not allow reserved values may name an
  unsigned stack.

The core takes every chain it uses from the descriptor, and answers products'
chain info queries from its `chains` and `network`. The descriptor's TLD is the
one the wallet's reserved identities derive under. An invalid stack makes
the `TrUAPIHostRuntime` initializer throw
`NativeRuntimeConfigError.Invalid(reason:)`.

`HostRuntimeConfig.coinageInstanceId` is optional for legacy Coinage runtimes and required for instance-scoped Coinage
operations. Supply the same trusted asset instance as the native Coinage service. Do not substitute the main-purse
derivation identifier. Omission fails closed on instance-scoped runtimes.

Pass an existing native wallet as `nativeWallet:` when constructing `TrUAPIHostRuntime` if it owns Coinage custody.
The separate `NativeCoinageHost` protocol contains only `nativeCoinage(request:)`; it is not part of `HostBridge` or
product callbacks. Omitting it selects built-in Rust custody for Coinage operations. Once registered, a locked,
unavailable or failing native wallet never falls back to Rust, and product executions cannot replace it. This optional
custody callback is separate from the native payments bridges described in [Payments](#payments).

Validate the request's wallet root, **Coinage/People** genesis and asset instance against the service, preserve durable
native custody before returning an outgoing memo, and never expose memo secrets or native exception text to a product.
Regenerate bindings and rebuild the XCFramework together after changing this surface; generating Swift alone is not an
iOS build or funded-payment qualification.

`HostRuntimeConfig.installationStatus` is required. It says whether this phone is the user's active installation. Only the
active phone can use NFT purses. Pass the status the app last saved, or `.unknown` if it saved none. Report each change with
`notifyInstallationStatusChanged(status:)`:

| Status | When the app reports it | What the core does |
| --- | --- | --- |
| `.unknown` | It has not read which phone is active yet. | Product purse calls wait. |
| `.active` | This phone is the active one. | Runs NFT recovery, then serves purse calls. |
| `.handingOver` | The user confirmed a transfer to another phone. | Purse calls wait, and the data can be exported. |
| `.inactive(active:)` | Another phone is the active one. | Purse calls wait, and NFT recovery scans every other installation again once this phone is active. |

Create the runtime before the app makes this phone the active one. A runtime that starts as `.inactive` saves the need for that
scan before its constructor returns.

In a device transfer, the old phone first reports `.handingOver`. It then calls `exportDeviceTransferData(key:)` once for each
kind of core data. The new phone passes what it receives to `applyDeviceTransferData(batch:)` before it becomes the active one.
The app may split a batch into several messages. Each purse must arrive before or together with its cheques. Applying a
batch twice changes nothing.

`nftMovesInFlight()` counts the NFT moves that a transfer does not carry. Warn the user about them before it starts.

Install a `StackHostBridge` with `runtime.setStack(_:)` to follow the
descriptor the stack's operator publishes. The runtime fetches the descriptor
again on the core's schedule and whenever the app returns to the foreground.
It passes the bridge a `StackStatus` when the bridge is installed and each time
the status changes. A `StackNoticeTracker` made for users or testers turns each
status into what the app's stack banner shows. Without a bridge, the runtime
keeps the copy it started from. `StackStatus` in
[source.rs](../../rust/crates/truapi/src/stack/source.rs) documents its fields.

Before building the runtime, read the chains, services and contracts the app's
own features use, such as the stack's chains, the DUB and the dotNS contracts,
with `BundledStack.launchServices(databaseDirectory:)`, and pass them to each
runtime as `HostRuntimeConfig.launchServices`. Both are documented in
[config.rs](../../rust/crates/truapi/src/native/config.rs).
`staleChainCaches(chains:record:)` names the chains whose cached data the app drops, and
`BundledStack.chainId(role:)` gives the id of a role's chain before the app reads its launch services. Both are documented in
[host_chain.rs](../../rust/crates/truapi/src/stack/host_chain.rs) and config.rs.

`CoreRemoteConfigStore.open(storage:)` creates an in-memory store before runtime
startup. In builds with a debug menu, pass a synchronous `HostCoreStorage`
adapter for override persistence. Keep it separate from `HostBridge.coreStorage`,
which uses `HostCoreStorageBackend` for the runtime's scoped callbacks.
Rust restores the override map from one host-global slot before the first read.
An unreadable slot leaves Firebase values and defaults available. Pass `nil` in
other builds to skip storage and reject edits. Forward activated Firebase values
at launch, then pass the same store as `remoteConfig` to `TrUAPIHostRuntime`.

The runtime opens its database in `HostRuntimeConfig.databaseDirectory`, an
existing writable directory excluded from backups. Start it off the main thread.
After a failed open, retry runtime creation with the same Remote Config store.

Each `CoreRemoteConfig` case names a Firebase key in snake case. Its
`CoreRemoteConfigValue` is a `.bool`, `.number` or `.text`.

- `value(key:)` answers what a key reads, from any thread:
  its override, else the value Firebase holds, else its fallback (off, 0 or
  empty text). Reads wait while the store saves an override.
- `setRemoteValues(values:)` takes the string Remote Config holds for each key
  `states()` lists, at each launch and after each activation. It replaces what
  the store held. Leave out a key Firebase lacks. A string that is not of its
  key's type is dropped.
- `states()` lists each key with its Firebase value, its override, what it
  reads and whether it is sensitive, for a debug menu.
- Call `observeChanges(observer:)` before the first `states()` read. Read again
  when `onChange()` signals a change to a key's Firebase value or override.
  Keep the returned subscription until the screen closes, then call `cancel()`.
- `clearOverrides()` clears the host storage slot and every in-memory override.
  It keeps the activated Firebase values. The iOS app also calls it during factory reset.
- `setOverride(key:value:)` stores an override that wins over Firebase
  until an edit returns the key to the value it has without one. A value that
  is not of the key's type throws `NativeRemoteConfigOverrideError.WrongType`.
  A failed save or clear throws `NativeRemoteConfigOverrideError.NotStored`
  and leaves the visible values unchanged. With no storage, edits throw
  `NativeRemoteConfigOverrideError.NotAccepted`.

Run the package tests in their UIKit host on an iOS simulator (the xcframework has no macOS slice). The helper installs pinned XcodeGen under `.agent/tools`, generates the project, and selects an available simulator:

```bash
# from the repo root
./ios/truapi-host/scripts/test.sh
```

`ProductNetworkAccessTests` has a separate, once-per-suite stock WebKit readiness prerequisite. It loads a loopback page and waits for that page's JavaScript message in an uninstrumented WKWebView, before creating any TrUAPI runtime, bridge, or SDK scripts. This prerequisite has a 60-second limit and reports navigation errors or a terminated WebContent process as suite failures; it never retries failed tests. The probe remains alive until suite teardown, while every product test still creates its own WKWebView and runs the real SDK/permission path with the unchanged 15-second page/operation deadlines and one-minute test limits. The prerequisite uses Swift Testing's suite-scoping API (Xcode 16.3+).

The separation is necessary even on the prebooted device: [a cold iOS 18.5 CI run](https://github.com/paritytech/trinity-user-agents/actions/runs/37877467238/job/113649679663) recorded GPU/Networking launches taking 40.46/40.36 seconds, after the first two product pages had already exhausted their 15-second deadlines; the remaining four tests passed. Simulator boot completion alone therefore cannot establish WebKit readiness. Neither the readiness probe nor the local product fixtures query Safari's Safe Browsing database. This prerequisite is not a cold-device SDK startup benchmark; product initialization and authorization are still exercised without preinitializing the SDK.

## Shared product workers

Create one `TrUAPICoreStorageScope` per runtime and pass it both to the runtime constructor and when the worker engine opens an attempt. This groups its App, Widget and Worker connections for permission refreshes when native runtimes share a store. For each start, the Swift engine returns a `WorkerLaunch` while its task opens the execution through the attempt, loads the module in its WKWebView and calls `attempt.moduleStarted()`. Rust discards late acknowledgements if demand ended or a replacement has started. Native hosts can pass `media:` when opening an App or Worker; Widgets do not host native calls.

`claimWorker(productId:)` returns a claim for a product the stack serves, or `nil` for an unserved product and for any product after `shutdownProductWorkers()`. Call `await claim.waitForExecution()` to get that product’s ready execution and use it to send Chat actions or render. Each consumer calls `release()` on its own claim. Pending and future waits on a released claim return `nil`, even when another consumer keeps the worker running. Rust calls `stop()` on that launch after the final reference ends.

## Chat

A host serving Chat passes a `ChatHostBridge` when its WebView host opens
the worker attempt. Chat requires an active session.

The bridge carries the requests of Chat Extension v2. `registerBot`,
`postMessage`, `setRoomFooter` and `listRooms` have no default, and a host
implements one of the two `createRoom` methods: the default
`createRoom(roomId:name:icon:)` refuses the room. The other requests have
defaults for a host that does not serve them yet:
`createRoom(roomId:name:icon:config:)` creates the room only with
`ChatRoomConfig.hostDefault`, through `createRoom(roomId:name:icon:)`, and
refuses any other configuration before it creates anything, `room(roomId:)`
finds the room in `listRooms()` and pairs a room that the product hosts with
`ChatRoomConfig.hostDefault`, `setRoomMetadata`, `setRoomPreview` and
`deleteRoom` answer `ChatRoomChangeOutcome.unsupported`, and `updateFeed`
answers `ChatFeedOutcome.unsupported`, which the product receives as
`Unsupported`. A host that serves one of them answers `.applied`. A room the
product declares nothing for is a room the host stores, with the name and icon
of `createRoom` and the text input.

| Request | What the host does |
| --- | --- |
| `createRoom(roomId:name:icon:config:)` | Creates or resolves the room and keeps its configuration in the same step, across restarts. A room id is unique only among the rooms of one product, so the host keeps each room under the product and the id, and never changes a room that the product does not host: a room of another product with the same id, or a room that the product takes part in as a bot. The icon is an `ImageSource` the core accepted (inline PNG, JPEG or WebP bytes of at most 64 KiB, a Bulletin CID, or a path in the product archive), or nil for no icon. For a request of the earlier client, an icon that the earlier rules refuse still fails the request. Of the icons they accept, an inline PNG, JPEG or WebP image sent as a `data:` URL with a Base64 payload arrives as its bytes, and any other, such as an `https` URL, an inline GIF or AVIF image, or an image `data:` URL without a Base64 payload, creates the room without a custom icon. The default passes the icon to the three-argument `createRoom` as text, made by `chatRoomIconText`. Throw `HostChatCreateRoomError.UnsupportedConfig` for a configuration the host cannot keep, before it creates anything |
| `room(roomId:)` | Answers how the product takes part in the room: `.unknown` for a room the product never created, `.bot` for a room it takes part in as a bot, or `.hosted(config:)` with the configuration of the last `createRoom` of a room it hosts. The host looks the room up among the rooms of the product only, and throws when it cannot read its rooms. The core reads it once before each change to a room |
| `setRoomMetadata`, `setRoomPreview` | Replace the name, description and empty-room text, and keep, remove or replace the icon (`ChatIconChange`); and how the room shows in the chat list (sort time, pinning, badge, which can be an image, the newest message and reaction the preview line is made from, or an activity line that replaces it) |
| `deleteRoom` | Deletes the room with its messages, cache and declarations, and closes its screen. The core has not checked that the product created the room, so the host deletes only a room that the product hosts, and does nothing for any other id |
| `updateFeed` | Applies one change to the messages, a deletion included; `persist` is `true` for a room the host stores. Answers `ChatFeedOutcome.applied`, or `.refused(error:)` with the `HostChatUpdateFeedError` that names why it did not apply the change |
| `setRoomFooter` | Shows the text input, nothing, or a card that the product draws |

The core checks that the product created the room before it calls any of
these, except `createRoom` and `deleteRoom`, and bounds and screens every
field. It calls `deleteRoom` for every room except one that the product takes
part in as a bot, so a room that does not exist is not an error.

```swift
// Called from a shared dispatch pool, so the backing store must be
// thread-safe, and a slow call here stalls other product executions.
final class MyChatBridge: ChatHostBridge, @unchecked Sendable {
    private let store: ChatStore

    init(store: ChatStore) { self.store = store }

    // The room and its configuration land in one write.
    func createRoom(roomId: String, name: String, icon: ImageSource?, config: ChatRoomConfig) throws
        -> ChatRoomRegistrationStatus
    {
        store.putRoom(roomId, name: name, icon: icon, config: config) ? .new : .exists
    }

    func registerBot(botId: String, name: String, icon: String) throws
        -> ChatBotRegistrationStatus
    {
        store.putBot(botId, name: name, icon: icon) ? .new : .exists
    }

    func postMessage(roomId: String, content: ChatMessageContent, alt: String?) throws -> String {
        if case .file = content {
            // Declining a variant is how a host opts out of rendering one.
            // Throw `HostRejection.Rejected` (or a `LocalizedError`) so the
            // product receives your reason rather than a bare type name.
            throw HostRejection.Rejected(reason: "this host cannot render file cards")
        }
        return store.append(roomId, content: content, alt: alt)
    }

    func setRoomFooter(roomId: String, footer: ChatRoomFooter) throws {
        store.setFooter(roomId, footer: footer)
    }

    func listRooms() throws -> [ChatRoom] { store.rooms() }

    // How the product takes part in the room, and its configuration, in one
    // read: `.unknown`, `.bot` or `.hosted(config:)`.
    func room(roomId: String) throws -> ChatRoomState { store.room(roomId) }

    func updateFeed(roomId: String, update: ChatFeedUpdate, persist: Bool) throws -> ChatFeedOutcome {
        store.apply(update, to: roomId, persist: persist) ? .applied : .refused(error: .unknownMessage)
    }
}

// Chat needs an active runtime session. In the worker started by start(attempt:):
let execution = try attempt.openExecution(
    bridge: bridge,
    storageScope: storageScope,
    chat: MyChatBridge(store: store)
)
let endpoint = try execution.startWsBridge()
```

The core bounds and screens the product-supplied fields it forwards — ids, names, icons, message bodies, URLs, and the
action and media counts. Ids and names are also normalized; a message body is bounded and screened but passed through
byte-for-byte, and `ChatFile.sizeBytes` is product-asserted and unverified. Contextual output escaping is the host's
job.

The id `postMessage` returns is the correlation key `ActionTrigger.messageId`
carries back, so it must name that message for as long as the host stores it.
`alt` is the product's one-line description of the message, already trimmed
and screened. Show it where the message is listed rather than drawn, such as a
chat list preview of a custom card. Only a custom message carries one, since
every other kind previews from its own content.
Ids arriving _in_ a `Reaction` or `ReactionRemoved` are product-chosen and
untrusted: they may name a message in another room, or one that never existed.

## Pocket

The core keeps the Pocket collection in its database: the cards in the Pocket
and the newest face of each. Products reach it only from a Worker execution
with an active session. The runtime pins the privileged products' cards on its
stack's network, which the `pocket` usages of `Stack.privilegedProducts()` list,
and the host reads and edits the collection on the runtime.

```swift
// Every card, pinned first, now and after each change.
for try await cards in runtime.pocketCards() { show(cards) }

// A card the user approved, with the face they approved it by.
let game = try ProductId("game.paseo")
try await runtime.addPocketCard(productId: game, cardId: "loyalty", title: "Loyalty", face: face)
let removal = try await runtime.removePocketCard(productId: game, cardId: "loyalty")
let kept = try await runtime.pocketCardFace(productId: game, cardId: "loyalty")
```

The core keeps the newest face of a card from every Pocket card render, so a
card has one to show while its worker is down and at cold start.

## Materials

With the `materialsEnabled` key on, the core resolves the `Materials`
nodes of any tree: for each, in order, whether it loads, draws its layers (each with
its Metal shaders and where each value and texture goes) or draws plain and
why. Pass the execution that drew a worker body so the runtime can report material
fallbacks to the product. For a saved face or a preview, call the overload that takes the tree alone.

```swift
let resolution = try runtime.resolveMaterials(
    for: execution, tree: face, context: .pocketCard(cardId: "loyalty"), floatFilterable: false
)
for await materials in resolution.resolved { draw(materials) }

// A shader that did not compile, or an image argument that could not be used.
resolution.report(node: 0, material: id, reason: .unsupported)
let reason = checkMaterialImage(bytes: image)
let noise = materialNoise(seed: materials.noiseSeed)
```

Start resolving a new tree before cancelling the old one, so the materials
they share keep their fetch.

On the observed worker execution, `publishChatAction` delivers a user's action
to the product and buffers up to 64 actions before it subscribes. `notifyChatRoomsChanged`
republishes the room list. `render` streams `RendererNode` trees for one render
context. `runtime.publishWorkerRendererAction(productId:action:)` delivers a
press to the product's running worker, whichever execution that is. On the
owning product connection, `sessionChatIdentityKey` reads the session's X25519
chat identity private key, which must not be logged or persisted. A feature calls
`runtime.claimWorker(productId:)` when it needs the worker and calls `release()`
on that claim when its work ends. The first claim starts the worker on the
runtime's worker engine and the last release stops it. Two rules the core
cannot check are the host's to keep: send a render context only for a surface
the product's manifest `includes`, and publish a renderer action only from the
current tree of an open render stream.

The runtime answers other devices pairing with it: `notifyPairingAllowanceAllocation(deeplink:)` and
`notifyPairingFailed(announced:reason:)` are the two notices a peer gets before the answer,
`establishPairing(deeplink:)` is the answer, `resumePairing(peer:)` serves the session for its whole life and belongs in
its own task, and `disconnectPairedHost(peer:)` ends it. Only `.peerDisconnected` from `resumePairing` authorises
dropping the stored pairing. The host persists the peer between answering and serving, which is why those are separate
calls.

Two steps around them are the host's. `establishPairing` signs its answer with this host's own SSO statement identity,
so `.walletSso` has to be allocated before it runs, and the peer's device statement account has to be tracked alongside
it for the peer to author into the session: `parsePairingDeeplink(deeplink:)` reads that account out of the deeplink
before any notice goes out, and a pairing that then fails untracks it again unless the device was already paired.
`disconnectPairedHost` submits the notice and nothing more, so ending a pairing also means cancelling that peer's
`resumePairing` task and untracking its renewal account; dropping the stored pairing alone leaves both running.

Which undo a failure owes is the thrown case, not the message: `.rejected` means the peer may already have been reached
and its target tracked, while `.undecodableDeeplink` is refused before either happens and leaves nothing to undo.

The core prompts for nothing along the way, so asking the user is the host's too. `parsePairingDeeplink` returns the
peer's `metadata` alongside it for that prompt: the host name, version, icon and platform the peer put in its QR,
trimmed and stripped of the control characters and bidirectional overrides that would otherwise rewrite the prompt's own
text around them, capped at 512 characters, and `nil` where nothing renderable was sent. Safe to render is not verified:
nothing signs that metadata, so a prompt built from it says what the peer calls itself, never who it is.

The handle `notifyPairingAllowanceAllocation` returns holds the responder statement secret its notice was signed with,
and nothing consumes it, so drop the last reference once the pairing settles rather than holding it for the life of the
session.

`devicePaired` on the runtime bridge reports a device that finished pairing with this signing host, carrying the
`PairedSsoPeer` the pairing produced. The core has no chat of its own, so announcing the new device to the user's
existing contacts is the host's to do. It fires at least once per pairing, so a device that pairs again reports again; a
resumed pairing reports nothing, so the host keeps its own record of which devices it has already seen. It arrives on
the thread answering the handshake, so hand the device off rather than announcing it inline. Defaults to a no-op for a
host that answers no pairing.

`currentInstallation()` on the runtime bridge returns the 32-byte id of the
current app installation, the one the host registers for recovery. NFT purse
item keys are derived under it. Defaults to a rejection, which fails
`createItems`.

`encryptedStorageRead(key:)`, `encryptedStorageWrite(key:value:)` and
`encryptedStorageDelete(key:)` on the runtime bridge keep values encrypted at
rest and out of backups, such as Keychain items with a `ThisDeviceOnly`
accessibility. The core stores secrets there that its database must not hold. A
missing key reads as `nil`; throw when the store cannot be read or a value no
longer decrypts. Deleting a missing key succeeds. Defaults to a rejection,
which turns off the features that need it.

`durableWorkChanged(pending:)` on the runtime bridge reports whether the core
has durable transactions still awaiting a verdict, starting with the state it
finds at launch. While it is `true`, schedule a background task (a
`BGProcessingTask` requiring network connectivity) that awaits
`runDurableRecovery()`, which returns once nothing is live and throws when
recovery stopped early, so the task is retried. Defaults to a no-op for a host
that runs no durable work.

## Game

A host that can hold reminders implements `GameHostBridge` and passes it
as `game:` when opening the execution. Hosts without the bridge pass nothing and Game
calls answer unsupported, as they do for every product but the game product,
`dim2`.

```swift
final class MyGameBridge: GameHostBridge, @unchecked Sendable {
    private let reminders: ReminderStore

    init(reminders: ReminderStore) { self.reminders = reminders }

    func scheduleReminder(startsAt: UInt64) async throws -> HostRemindNextGameResponse {
        try await reminders.hold(startsAt: startsAt)
        return HostRemindNextGameResponse(alarm: .granted, notifications: .notAsked, calendar: .granted)
    }

    func cancelReminder() async throws {
        reminders.drop()
    }
}

// In the WebView host's start(attempt:) callback for dim2.
let execution = try attempt.openExecution(bridge: bridge, game: MyGameBridge(reminders: reminderStore))
```

The host holds one reminder per product: a `scheduleReminder` replaces the
reminder the same product already holds. The core asks for no per-product
consent. On every schedule the host asks the OS for the permission that
delivers the reminder on that device and then for the calendar, adds the game
to the calendar whatever the lead time, keeps the reminder across app kill and
device reboot, and drops it once the game has started. When the OS refuses the
calendar or the permission that delivers the reminder, the host drops the
reminder the product held and throws. A `scheduleReminder` that throws reaches
the product as a host failure carrying its reason, and one that returns tells
the product what the OS said about the alarm, notifications and the calendar.

## Funding

A host with a funding overlay implements `FundingHostBridge` and installs it
once with `runtime.setFunding(_:)`, before opening any product execution.
Without it, Funding calls answer unsupported. Products and the host's own
Balance card reach the same overlay: the card opens a session with
`openFunding(direction:amount:)`, a product with its own Funding request, and
either way the core calls `presentFunding`.

The core owns the sessions and keeps what the host draws. It calls
`fundingChanged(intent:kind:)` whenever something changes, and the host reads
the new state back: `fundingSession(intent:)` and `fundingProgress(intent:)`
for `.session`, `fundingOptions(intent:)` for `.options` and
`fundingQuotes(intent:)` for `.quotes`. Before `presentFunding` is called, the
session's options name its providers and the rails, asset and tokens a
selection can use. While `presentFunding` waits, the session is live:
report the user's rail, asset, network, country and currency with
`selectFundingOptions(intent:selection:)` whenever one changes, price it
with `getFundingQuote(intent:amount:)` on that selection (the quote list carries the request id the
call returned, `pending` rows first, and once every provider answered without
a quote, the reason they gave and what it says about the amount; the core asks
again every minute, each row keeping its answer until the provider answers
again, until the session is handed over or the overlay closes, and a new
`getFundingQuote` replaces the ask), hand it to the chosen provider with
`selectFundingProvider(intent:providerId:quoteId:)`, and only then answer
`.started`. Answering `.dismissed` discards the session. A provider that needs
one of its own screens asks first through `providerFrameRequested`; the core
calls `presentProviderFrame` only once the host opened it with
`openProviderFrame(intent:)`, at once while the user looks at the session or
after a tap on a notice, and `fundingFrameWaiting(intent:)` says whether one
still waits, so the notice can be shown again after redrawing. Whether the session
waits on a transfer the user makes outside the frame is on its progress
(`awaitsUserTransfer`). It is answered `.closed` when the screen closed itself or the core
closed it because the payment moved, `.dismissed` when the user closed it and
`.returned(url:)` when the page navigated to the request's `return_url`.

`startFundingWhenQuoted(intent:requestId:)` hands the session to the best quote
once every provider answered, until `cancelFundingAutoStart(intent:)`, a new ask
or another selection. `fundingAmountIssue(intent:amount:spendable:)` says what
is wrong with an amount for the selection, and `fundingAvailable()` whether any
provider is offered, read again on `.providers`.

`fundingEntries()` lists every session the core announced with its progress,
`fundingHistory()` the ended ones as summaries, each with how it ended in
`ended`, and `fundingSummary(intent:)` one of them. `fundingSessionOpen(intent:)`
says whether a session's overlay can be shown again. Ended sessions keep being
handed over on each resume until the host records each with
`acknowledgeFundingSession(intent:)`, which it calls only while the history is
on screen. `setFundingProviderConfig(publishedNames:)` lists the providers the
remote configuration names, without a TLD, on every refresh; amounts cross as decimal strings of CASH units. Free functions hold
the rules both apps share: the `fundingPage*` checks
for a provider's page, `productSource(...)` and `archiveFile(...)` for where a
product runs from and which file answers a request, and
`fundingResumePending(databaseDirectory:)` for starting the core at launch.

## Payments

A host with a wallet serves top-ups, payments and the spendable balance by
installing `TopUpHostBridge`, `PaymentHostBridge` and `BalanceHostBridge` once
on the runtime, before any product opens. A runtime without one answers the
matching calls `Unsupported`.

```swift
runtime.setTopUp(wallet)
runtime.setPayments(wallet)
runtime.setBalance(wallet)

// While the core follows an id or the balance:
runtime.notifyTopUpStatus(productId: productId, id: id, status: .claiming)
runtime.notifyPaymentStatus(productId: productId, id: id, status: .completed)
runtime.notifyBalance(available: "1500000000")
```

The core checks the session, the source keys, a positive amount and the
product's balance access, so the host never prompts for balance access. A
payment the balance cannot cover throws `HostPaymentError.InsufficientBalance`,
which the core turns into `Rejected` for a product without balance access. The
balance is what a payment can spend now, as a decimal string of CASH units.

The core decides which ids to follow. It calls `followTopUp`,
`followPayment` and `followBalance`, and the host follows its engine's stream,
pushing what it reports through `notifyTopUpStatus`, `notifyPaymentStatus` and
`notifyBalance` until the call returns. The core keeps the latest status per
id, relays it to the products following that id and cancels the call once it
has a final status.

## Architecture

```text
                 Product app in WKWebView
                 /                     \
          Public calls          Network/media requests
                 |                      |
                 |              Private permission methods
                 \                     /
                   Shared SDK transport
                           |
                   Replaceable WebSocket
                           |  ws://127.0.0.1:<port>/?t=<token>
                   Shared Rust listener
                           |
                   Product execution
```

The bootstrap supplies the execution endpoint to the shared container, which consumes and removes `window.__truapi_localhost` before product scripts run. The container creates one SDK connection for public calls and private permission checks, then exposes a frame channel over it through `window.__HOST_API_TRANSPORT__`. The product's SDK builds its own client over that channel, so frames are encoded by the `@parity/truapi` the product ships. The Rust core handles the wire protocol directly. Outbound responses and host-side capability callbacks (`navigateTo`, `pushNotification`, `cancelNotification`, `devicePermission`, `setExpandedCardCovered`, `turnExpandedCard`, `remotePermission`, `authStateChanged`, core storage, chain JSON-RPC, confirmations, preimage, theme, `featureSupported`, `storage`) reach the embedder through `HostCallbacks`.

## Permissions split

The core's `Permissions` platform trait has two methods, and so does `HostCallbacks`:

- `devicePermission(product:request:)` - product consent for device capabilities (camera, mic, location, push).
  `request` is a typed `HostDevicePermissionRequest`.
- `remotePermission(product:request:)` - per-product capabilities. `request` is a typed `RemotePermission`.

`product` is the requesting execution's `ProductExecutionConfig`.

Both return `PermissionDecision`: `.allowOnce`, `.allowAlways`, or `.deny`. Preserve the user’s choice; the core keeps one-use grants in memory and consumes them at the authorized operation. OS refusal after app consent should throw instead of returning `.deny`, which records a product denial. Executions expose the read-only `permissionAuthorizationStatus`; native settings administration belongs to the process-owned `TrUAPIHostRuntime`, whose async mutation closes affected executions and fences stale consent.

Identity and account access reviews use `confirmPermission(review:)`, which also returns `PermissionDecision`. Override
it to preserve Allow once. Its compatibility default maps `confirmUserAction`'s Boolean approval to `.allowAlways`;
signing and other single-action reviews continue to use that Boolean callback.

Title each prompt with the product `confirmationAskingProduct(review:)` returns, so every host names the same product
for the same review. It is nil only for a relayed signature with the wallet's identity account, which names no product.

Fetch, XHR, WebSocket connections, notification scheduling, external navigation and existing remote-operation gates
consume temporary grants. The shared container authorizes each `getUserMedia` call through
`authorize_device_permission`, camera before microphone. Each approval consumes its one-use grant for that attempt: a
later microphone denial or native capture failure does not restore the camera grant. The returned stream remains usable
until stopped; another capture requires new authorization.

Motion has no container gate: WebKit consults its `requestDeviceOrientationAndMotionPermissionFor` delegate only during the product's user gesture, which a round trip through the container would lose. The embedder's delegate answers it with `TrUAPIProductExecution.authorizeDevicePermission(.motion)`, which resolves the saved decision, consumes a one-use grant, or prompts. WebKit caches the answer per origin in the web view's data store and offers no API to clear it, so within one app launch a product's first motion answer also applies to later requests.

The container enforces product consent, while native media delegates resolve OS permission without consuming product
consent again. An OS grant does not establish product consent. This boundary requires the container to run before
product code in every frame, with its native methods and prototypes locked. SPA and Chat install it at document start.
Authorization uses a private transport and response handler with captured browser primitives, so replacing public SDK
replies, collection methods or Promise methods cannot approve a pending capture.

### Native settings and legacy consumers

Use the same runtime supplied by the app's `ServiceCoordinator`, not a second runtime or a settings-owned permission store:

- `permissionAuthorizationProducts()` and `permissionAuthorizations(productId:)` enumerate existing persisted core keys and return canonical `{ request, status }` records. Implement `HostCoreStorageBackend.keys()` over the actual core namespace; the default throws unsupported, never an empty successful snapshot.
- `importPermissionAuthorizations(productId:entries:)` atomically fills only missing entries. Existing native grants, denials, and reset tombstones win over old legacy rows. Keep legacy-only permission types in their existing repository. Preserve exact multi-domain request identity rather than flattening a bundle denial into singleton denials.
- `setPermissionAuthorizationStatus(productId:request:status:)` is the explicit settings mutation. Await success before acknowledging removal; show failures while the settings view is still present. `.notDetermined` persists a reset tombstone, permits a future prompt, invalidates pending and one-time grants, and closes affected product executions.
- Legacy prompt consumers capture `try permissionAuthorizationRevision(productId:)` **before** prompting and commit persistent answers with `setPermissionAuthorizationStatusIfCurrent(..., revision:)`. A false result rejects a stale answer. Temporary legacy grants carry that same revision and are ignored after revocation.
- Every `HostBridge` implements `permissionAuthorizationsChanged(productId:)`. The process bridge forwards it to settings subscriptions. Shell runtimes inspect `execution.isClosed()` on this notification and tear down the affected WebView/engine and live media; an ordinary grant must not tear down an open execution.

In the iOS app, Chat and Pocket share a worker rather than owning separate engines. Rust owns the worker attempt and its execution; stopping an attempt cancels its startup and disposes the associated WebView, media and chain connections. A delayed callback from that attempt cannot affect its replacement.

The iOS app merges canonical decisions with legacy-only rows both in per-product settings and the apps-with-permissions list. Permission switches remain on and navigation is held while revocation is pending; storage or notification-cancellation errors remain visible and can be retried. Scope remains the existing product/request scope (including bare product labels for account-access decisions), not an account-specific grant.

## SSO session handling

An externally owned SSO transport calls `openSsoService` for each peer with its own statement-account and encryption public keys. Rust verifies both against the active wallet and binds the returned service to that activation. Locking or reactivating the wallet invalidates the binding, including reactivation with the same secret.

```swift
let service = try runtime.openSsoService(
    ownStatementAccountId: statementAccountId,
    ownEncryptionPublicKey: encryptionPublicKey
)
```

Retain one generated service per authenticated peer. Before queueing each decrypted SCALE message, call `service.handleSsoControl(message:)`: a non-nil outcome handles the message immediately, allowing Cancel to reach a running request. Queue only nil results, in arrival order, for `service.handleSsoRequest(message:)`. Both calls use the same service and withdrawal state. Malformed messages throw.

The generated `SsoRequestOutcome` distinguishes these results:

- `.response(message:)`: SCALE-encoded reply to post over the same authenticated transport, including not-connected errors after wallet replacement.
- `.disconnected`: the peer ended the session; tear down its transport and records.
- `.ignored`: nothing to post.

Confirmation-gated requests suspend on `confirmUserAction` or `confirmPermission`. Release each service with its peer transport. An invalid binding cannot be reused after wallet activation; recreate the coordinator and verify its transport keys again.

`runtime.prepareDisconnectRequest()` builds the SCALE-encoded `Disconnected` message without requiring an active wallet. Posting and record cleanup stay with the host.

## Device encryption key

The core keeps this device's X25519 encryption key. Chat and device sync encrypt with `deviceEncryptionKey()`, and `SessionUiInfo.deviceEncPublicKey` carries its public key on every `AuthState.connected`. The core generates the key on first read.

A host that announced a key of its own before the core kept one passes it as `HostRuntimeConfig.deviceEncryptionKey`. The core adopts it before the local session activates, so contacts addressing that key stay reachable, and the host can delete its own copy once the runtime is built.

A device that takes over another device's key in a device transfer calls `replaceDeviceEncryptionKey(secret:)` while it runs. The core stores the key, `deviceEncryptionKey()` returns it from then on, and an active session's `AuthState.connected` is announced again with the new public key. The core keeps no copy of the previous secret, and the host app has to unregister hosts paired under the previous key so they pair again. Hosts paired with the device it replaces keep that device's key, which this device now holds.

## Statement-store allowance renewal

Statement-store allowances are granted per period, so a host has to re-register the accounts it wants to keep writing.
They are not revoked the moment the period ends: `Resources.StmtStoreGraceWindow` keeps an ended period's allowances
active until cleanup catches up, 48 hours on `paseo-next-v2`. The runtime owns the ledger and the registration; the app
owns only the schedule.

Record the accounts to keep allowed. This needs an active session, so call it after `activateLocalSession` or after
pairing, not at construction:

```swift
try runtime.trackStatementRenewalTargets([
    .walletSso,
    .account(accountId: deviceStatementKey, label: "device"),
])
```

The ledger persists across launches, and an entry is dropped when the identity that promised it changes. `.walletSso`
and `.productStatementAllowance` are derivation recipes, so they survive that; `.account` carries a fixed account id and
does not. A dropped target is listed in `report.pruned`, which is how a host learns to re-track one and keep renewal
covering it. Re-tracking is idempotent, so the safe habit is to re-track the full set after every identity change rather
than trying to reason about what survived.

`statementRenewalTargets()` lists what the ledger holds, in the order it was tracked. It needs no active session, so a
`BGTaskScheduler` wake can read it on a cold start before deciding whether the pass is worth running. Each entry carries
an `owner`: a recipe has none and resolves under whichever identity is active, while a fixed account records the root
key that promised it. `statementRenewalOwnerKey()` returns that key for the active identity, and needs a session. An
entry whose owner is that key, or which has no owner, is one the next pass will renew; any other is one it will prune.

`untrackStatementRenewalAccount(accountId:)` drops one fixed account and reports whether the ledger held it. It is
scoped to the active identity and so needs a session, and it never removes an entry another identity promised. A stale
entry does not deny you a slot forever, since registration replaces the oldest slot past its cooldown once a period is
full, but it does cost an allocation attempt every period and keeps churning the slot table, which is what untracking it
saves.

Only `.account` can be untracked. `.walletSso` and `.productStatementAllowance` are recipes with no removal path, so a
product you no longer run keeps being resolved and renewed until the promising identity changes.

Then run a pass from a background task, off the main thread. It needs an active session too, which is the whole
difficulty here: a `BGTaskScheduler` wake on a cold start has none until you restore one, and the pass then fails with
the bare reason `Disconnected`. Restore the session first, and read that reason as "not ready" rather than as a renewal
failure. `startStatementAllowanceRenewal()` does not need this care, since its loop skips a tick with no session and
retries.

```swift
let report = try runtime.renewStatementAllowances()
for outcome in report.outcomes {
    log("\(outcome.label): \(outcome.status)")
}
for label in report.pruned {
    // Promised by a previous identity and discarded; re-track to keep it renewed.
    log("dropped: \(label)")
}
if report.slotsExhausted {
    // Every slot for this period is taken and none was replaceable.
}
```

One scheduled pass per period is enough, with room to spare: an allowance stays usable for
`Resources.StmtStoreGraceWindow` past its boundary, which is 48 hours on `paseo-next-v2`, so a missed wake-up is
recoverable rather than fatal. `nextStatementRenewalDelay()` reports the in-process loop's retry cadence, capped at an
hour; a `BGTaskScheduler` host should read a value under an hour as the boundary approaching rather than requesting a
wake-up every hour for a pass that will almost always report `alreadyAllocated`.

### Answering the scheduler

A pass reports per target and only throws when it could not run at all, so decide from the report rather than from the
absence of an error:

- every status `Registered` or `AlreadyAllocated`: completed successfully.
- any status `Failed`: complete unsuccessfully and submit a fresh request, since iOS does not reschedule one for you.
  The grace window means that request can wait for the next opportunistic wake rather than a tight loop.
- any status `SkippedExhausted`, or `report.slotsExhausted`: completed successfully. Retrying cannot free a slot, only
  time or a replacement can, so a retry here only burns background budget. It does mean an allowance went unrenewed, so
  tell the person rather than only logging it.
- a throw carrying `Disconnected` before a session is restored: not ready rather than failed. Restore a session and let
  the next wake run the pass.

Scheduling is one of three layers, and only the first needs the OS:

1. a `BGTaskScheduler` wake, which is the only one that covers an app nobody opens.
2. a pass on session activation, which covers an app somebody does.
3. on-demand allocation, which registers a product's own account for the current period when that product asks for a
   statement-store allowance and none is held. That covers the asking product, not the rest of the ledger, so it narrows
   the window rather than closing it.

`lastStatementRenewalReport()` returns the most recent pass the in-process loop ran, or `nil` if none has, which is "not
yet" rather than healthy. The loop returns nothing to its caller, so this is where a host driving it reads what it
achieved; checking on resume is enough to catch an exhausted period. A direct `renewStatementAllowances()` hands back
its own report and does not write here.

`startStatementAllowanceRenewal()` runs the same pass on an in-process loop instead. It suits a host that stays
resident; on iOS a suspended app stops ticking, so prefer `BGTaskScheduler` driving the one-shot call. A pass has no
cancellation, so several targets can outlast a short background budget; targets registered before the process is killed
are not lost, and read back as already allocated next time.

An account id must be exactly 32 bytes. Anything else is rejected where the bindings convert it, before any chain work happens.

## Example

> **Threading.** The runtime and each product execution fetch `HostBridge.coreStorage`
> during creation. Return an existing backend without doing I/O. The separate
> Remote Config storage callbacks run synchronously on the thread that calls the
> store and must not re-enter it.
>
> Bridge callbacks can run on background threads. Use `MainActor` or
> `DispatchQueue.main` before touching UIKit or WebKit. An async callback
> can suspend while a prompt is open. Synchronous callbacks such as
> `authStateChanged` must return promptly.

Core storage backends declare a stable `storageIdentifier` for their physical
store and namespace. Reuse that identifier across adapters and independent host
runtimes sharing the same store; different stores need different identifiers.
Backing operations finish their persistence before returning and must be safe
for concurrent access to different keys. The SDK owns process-wide per-slot
serialization and exact-byte compare/exchange, including cancellation-safe
policy-change enqueueing. Initial unanswered snapshots never emit revocation.
It refreshes the exact permission scope in every live core sharing that store,
including the writer's shared runtime. Authorized refreshes do not invalidate
ongoing consent; denied, unanswered or unreadable policy fences only its exact
scope. The async
`setPermissionAuthorizationStatus` waits for this fanout only after its native
setter returns. `refreshPermissionAuthorization` is a read-only host admin call;
neither operation exposes storage, SDP, ICE, or media tracks to products.

```swift
import Foundation
import WebKit
import TrUAPIHost

final class MyStorage: HostStorageBackend, @unchecked Sendable {
    private var values: [String: Data] = [:]

    func read(key: String) throws -> Data? { values[key] }
    func write(key: String, value: Data) throws { values[key] = value }
    func clear(key: String) throws { values.removeValue(forKey: key) }
    func keys(prefix: String) throws -> [String] { values.keys.filter { $0.hasPrefix(prefix) } }
}

final class MyCoreStorage: HostCoreStorageBackend, @unchecked Sendable {
    // This example owns a new in-memory store. Persistent adapters instead use
    // the same stable identifier for every adapter into their physical store.
    let storageIdentifier = UUID().uuidString
    private let lock = NSLock()
    private var values: [Data: Data] = [:]

    func read(key: Data) throws -> Data? {
        lock.lock(); defer { lock.unlock() }
        return values[key]
    }
    func write(key: Data, value: Data) throws {
        lock.lock(); defer { lock.unlock() }
        values[key] = value
    }
    func clear(key: Data) throws {
        lock.lock(); defer { lock.unlock() }
        values.removeValue(forKey: key)
    }
    func keys() throws -> [Data] {
        lock.lock(); defer { lock.unlock() }
        return Array(values.keys)
    }
}

final class MyBridge: HostBridge, @unchecked Sendable {
    let storage: HostStorageBackend = MyStorage()
    let coreStorage: HostCoreStorageBackend = MyCoreStorage()

    func onCoreLog(marker: String, detail: String) { /* log */ }

    func permissionAuthorizationsChanged(productId: String) {
        NotificationCenter.default.post(
            name: Notification.Name("ProductPermissionAuthorizationsChanged"),
            object: productId
        )
    }

    func navigateTo(url: String) async throws {
        await MainActor.run { /* UIApplication.shared.open(...) */ }
    }

    func pushNotification(request: HostPushNotificationRequest) async throws -> UInt32 {
        let id: UInt32 = 1
        await MainActor.run { /* schedule request.text / request.deeplink / request.scheduledAt */ }
        return id
    }

    func cancelNotification(id: UInt32) throws {
        DispatchQueue.main.async { /* cancel notification */ }
    }

    func devicePermission(
        product: ProductExecutionConfig,
        request: HostDevicePermissionRequest
    ) async throws -> PermissionDecision {
        // Awaited by the core: present the prompt and suspend until the user
        // decides. Other TrUAPI traffic keeps flowing while suspended.
        await MainActor.run { /* show prompt for request (.camera, .microphone, ...); */ PermissionDecision.deny }
    }

    func remotePermission(
        product: ProductExecutionConfig,
        request: RemotePermission
    ) async throws -> PermissionDecision {
        await MainActor.run { /* show prompt for request (.chainSubmit, .remote(domains:), ...); */ PermissionDecision.deny }
    }

    // Core-owned auth state stream: render `.connected`/`.disconnected` as the
    // account badge and `.loginFailed` as a retryable error, unless its `kind`
    // is `.noFreeAllowanceSlots`, which is unlikely to succeed before the
    // period rolls over, so retry should not be the primary action. This native
    // runtime is a signing host, so `.pairing` and `.authenticating` are not
    // emitted. Activate the session with `runtime.activateLocalSession(...)`.
    func authStateChanged(state: AuthState) {
        DispatchQueue.main.async { /* render the state */ }
    }

    func chainConnect(genesisHash: Data) throws -> UInt32? {
        let id: UInt32 = 1
        DispatchQueue.main.async { /* open JSON-RPC connection, forward responses via runtime.notifyChainResponse */ }
        return id
    }

    func chainSend(connectionId: UInt32, request: String) throws {
        /* send JSON-RPC request on the host connection */
    }

    func chainClose(connectionId: UInt32) throws {
        /* close host connection */
    }

    func confirmUserAction(review: UserConfirmationReview) async throws -> Bool {
        // Switch on the review variant (.signPayload, .createTransaction, ...)
        // to render the confirmation prompt with its typed fields.
        await MainActor.run { /* render review; */ false }
    }

    func confirmPermission(review: UserConfirmationReview) async throws -> PermissionDecision {
        await MainActor.run { /* render permission review; */ PermissionDecision.deny }
    }

    func lookupPreimage(key: Data) async throws -> Data? { nil }

    func currentTheme() throws -> HostThemeSubscribeItem {
        HostThemeSubscribeItem(name: .default, variant: .dark)
    }

    func featureSupported(request: HostFeatureSupportedRequest) async throws -> Bool { false }

}

// This host runs no workers. One that does boots each worker in `start`, as
// "Shared product workers" describes.
final class NoWorkers: WorkerEngine, WorkerLaunch, Sendable {
    func start(attempt: WorkerAttempt) -> any WorkerLaunch { self }
    func stop() {}
}

let bridge = MyBridge()
let configURL = Bundle.main.url(forResource: "stack.build", withExtension: "json")!
let descriptorURL = Bundle.main.url(forResource: "stack", withExtension: "json")!
let runtimeConfig = HostRuntimeConfig(
    hostName: "My Host",
    hostIcon: "https://host.example/icon.png",
    stack: BundledStack(
        config: try Data(contentsOf: configURL),
        descriptor: try Data(contentsOf: descriptorURL)
    ),
    databaseDirectory: databaseDirectory, // existing app-private directory, excluded from backups
    installationStatus: savedInstallationStatus
)
let remoteConfig = CoreRemoteConfigStore.open(storage: nil)
let runtime = try TrUAPIHostRuntime(
    bridge: bridge, runtimeConfig: runtimeConfig, remoteConfig: remoteConfig, workerEngine: NoWorkers()
)
try runtime.activateLocalSession(secret: entropyBytes, liteUsername: nil)
let execution = try runtime.openAppExecution(
    bridge: bridge,
    // An id the bundled stack serves: a name under the stack's TLD.
    productId: ProductId("my-product.paseo")
)
// The endpoint stays valid across backgrounding: iOS reclaims a suspended
// app's listening socket, and the runtime rebinds it on the same port when
// the app returns to the foreground.
let endpoint = try execution.startWsBridge()

// Call these from host/platform observers so native subscriptions see updates
// after their immediate current item.
execution.notifyThemeChanged(
    theme: HostThemeSubscribeItem(name: .default, variant: .dark)
)
execution.notifyPreimageChanged(key: preimageKey, value: preimageBytesOrNil)
runtime.notifyChainResponse(connectionId: chainConnectionId, json: jsonRpcResponse)
runtime.notifyChainClosed(connectionId: chainConnectionId)

// Install before loading. The product URL comes from trusted host resolution.
let configuration = WKWebViewConfiguration()
let webView = WKWebView(frame: .zero, configuration: configuration)
let productURL = URL(string: "https://your-product.example/")!
try TrUAPIHost.installProductScripts(
    into: webView,
    endpoint: endpoint
)
webView.load(URLRequest(url: productURL))

// Settings denials/resets close affected executions and cancel stale consent.
try await runtime.setPermissionAuthorizationStatus(
    productId: productId,
    request: .remote(RemotePermissionRequest(permission: .remote(domains: ["api.example.com"]))),
    status: .denied
)
// Tear down the closed WebView; open a fresh execution and WebView to continue.

// On view teardown:
webView.stopLoading()
execution.close()

// On logout:
runtime.disconnect()
```

The `@parity/truapi` SDK keeps the same client across connection loss. The container replaces the socket. Operations the host may have started fail with `ConnectionResetError`. A call not yet sent goes out on the replacement once its handshake completes, or fails the same way when the container stops redialing. Recreate read/watch subscriptions in the provider that owns them.

The shared container uses the same WebSocket as SDK calls and asks Rust to authorize each fetch or XHR before sending
it, and each remote WebSocket before connecting. It parses the URL with captured browser primitives and sends its
hostname to `authorize_remote_permission`; Rust normalizes and checks the domain. Swift supplies the endpoint and
handles native permission prompts; it does not relay individual network permission messages. An upfront permission
request and a network operation are separate, so an Allow once decision is consumed by the next permitted operation
rather than persisted.

XHR keeps native request headers, response types and browser CORS behavior. `open()` configures the request
synchronously; `send()` waits for permission before sending. Aborting or reopening during that wait cancels the pending
send. Synchronous XHR is unsupported because it cannot wait for an asynchronous permission decision.

A remote `WebSocket` starts in `CONNECTING` while Rust checks the same domain permission. Allow once permits that
connection and all its messages; a new connection checks again. Closing while permission is pending prevents the
connection from opening. Text, binary messages and subprotocols use the native socket after approval. The private host
connection uses the browser constructor captured before these gates are installed. Product-created sockets receive no
endpoint exemption.

Forwarded WebSocket events and XHR failures before sending are synthetic, with `isTrusted` set to `false`.

WebRTC uses the same private transport. Each peer connection asks Rust for permission at its first network method, such
as `createOffer`, and shares that decision across later methods on the connection. Allow once permits one connection.
New connections check the current permission without requiring a page reload.

To disable WebRTC, await `runtime.setPermissionAuthorizationStatus(productId:request:status:)` with the product's ID, a remote `.webRtc` request and `.denied` before opening its execution. This overrides saved grants and trusted-product auto-grants, which otherwise skip `remotePermission` callbacks. A denial/reset closes affected existing executions; tear down their WebViews and open fresh executions rather than reusing a closed execution's transport. An ordinary authorization grant does not close an execution.

Calls the host runs use the TrUAPI Media API (prototype wire trait 218). Pass a
trusted `NativeMediaCallbacks` implementation when opening the execution. The
callback owns the peer connections, capture and the native compositor views, and
its `Media*` values stay on the host. Product JavaScript never receives media
streams, SDP, ICE or peer addresses. Calling consent covers one product, network
and account, separately from microphone, camera and system screen-sharing
consent. Screen sharing is chosen through the ReplayKit extension of the
backend. Without relay credentials, a call still connects directly.

The installer adds the bootstrap and container scripts before loading. It preserves the host's website data store and
navigation delegate. Hosts that assemble their own script lists can keep using `LocalhostBridgeBootstrap.script`
followed by `ContainerScriptBundle.load()`, with the container injected into every frame.

`Worker`, `WebTransport` and `getDisplayMedia` screen capture are unavailable. Workers would provide a separate realm
with unguarded network APIs; WebTransport has no permission wrapper, and screen capture has no product permission.

Redirects and stylesheet/font loads retain native WebKit behavior. Redirect destinations are not separately authorized
by the fetch/XHR wrappers; direct DOM resource loads remain outside those wrappers. There is no content-rule
registration, global settings refresh or installation disposal requirement. Close the execution when its product stops,
and maintain the host's existing web-view navigation and teardown behavior.

Build the generated JavaScript SDK before the container: from the repository root, run `npm ci --ignore-scripts`,
`npm run build --prefix js/packages/truapi`, then `npm run build --prefix js/container`. A protocol change also requires
regenerating the SDK through the repository's normal build pipeline.

`ProductNetworkAccessTests` exercises grant/deny/revocation, one-use fetch, WebRTC and media authorization, native
redirects, stylesheet/font requests, and preserving a persistent store and existing navigation delegate. Media coverage
uses a capture stub with the actual private Rust permission transport; it does not require simulator camera hardware.
The tests require the built container, current Rust bindings and a real WKWebView in the UIKit test host. These
Apple-only tests cannot run on Linux.

## Build outputs in detail

`./scripts/rebuild.sh` orchestrates everything; the underlying pieces, should you need one in isolation:

Ordinary `cargo build -p truapi` produces only the Rust library. The packaging targets explicitly request a `staticlib` with `cargo rustc -p truapi --lib --crate-type staticlib` for each iOS slice, and a `cdylib` with `cargo rustc -p truapi --lib --crate-type cdylib --profile codegen` for binding generation. Use the Make targets to retain their profiles, target selection and deployment settings.

- **xcframework** — `make xcframework` (repo root) builds `truapi` for `aarch64-apple-ios` and `aarch64-apple-ios-sim` and bundles `target/truapi_server.xcframework`; the script copies it into `Binaries/` and strips the per-slice `module.modulemap` (module resolution comes from the `systemLibrary` target; the slice copy collides with other xcframeworks in Xcode's flat include dir).
- **bindings** — `make uniffi` (run automatically by `make xcframework`) emits the Swift bindings into `target/uniffi-swift-out/` via the workspace `uniffi-bindgen-cli`; `scripts/sync-bindings.sh` copies them into `Sources/TrUAPIHost/truapi.swift` and `Sources/truapiFFI/include/`, renaming the emitted `truapiFFI.modulemap` to `module.modulemap` so the SwiftPM `systemLibrary` target picks it up. `rebuild.sh` calls it, which is what puts Swift sources into the package before `xcodebuild` runs.
- **container** — `npm run build` in `js/container/` (repo root) bundles `src/index.ts` into `Sources/TrUAPIHost/Resources/truapi-container.js`.
