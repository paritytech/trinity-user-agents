# TrUAPI Android host adapter

_Kotlin wrapper around the TrUAPI Rust core (UniFFI). Wire decoding, request routing, and subscription lifecycle stay in
the Rust core; products connect through the localhost WebSocket bridge._

Distribution: a Maven AAR published to GitHub Packages by the `release-android` workflow. Each release bundles, built from the same source tree: `libtruapi.so` for arm64-v8a, armeabi-v7a and x86_64, the UniFFI Kotlin bindings (`uniffi.truapi.*`), the Kotlin host adapter (`io.parity.truapi.*`), and the browser container asset. Consumers need no Rust toolchain or NDK.

## Consume

Add the GitHub Packages repository and the artifact to your app's Gradle build (GitHub Packages requires authentication
even for public repos — any GitHub account token with `read:packages` works):

```kotlin
// settings.gradle.kts
dependencyResolutionManagement {
    repositories {
        google()
        mavenCentral()
        maven {
            url = uri("https://maven.pkg.github.com/paritytech/trinity-user-agents")
            credentials {
                username = providers.gradleProperty("gpr.user").orNull ?: System.getenv("GITHUB_ACTOR")
                password = providers.gradleProperty("gpr.key").orNull ?: System.getenv("GITHUB_TOKEN")
            }
        }
    }
}
```

```kotlin
// app/build.gradle.kts
dependencies {
    implementation("io.parity:truapi-host-android:0.1.0")
}
```

The package is public, so any authenticated GitHub identity can read it. In GitHub Actions that means the built-in
`GITHUB_TOKEN` with a `permissions: packages: read` block, no secret to create or rotate. Locally it means a personal
access token with `read:packages`, set once as `gpr.user` / `gpr.key` in `~/.gradle/gradle.properties`. A token without
that scope fails with 401 even though the package is public, which is how GitHub Packages treats Maven.

The consuming app must declare `android.permission.INTERNET` — the localhost WebSocket bridge binds a `127.0.0.1` TCP
socket, which requires it even for loopback.

`HostRuntimeConfig.stack` is required. It is the Trinity stack the build runs,
as a `BundledStack` of two byte arrays, read from the files the build ships:

- `config` is the build config, a `*.build.json` file. The core reads the
  stack's link, the build's policy on reserved values and the ids the app
  keeps the stack's chains under from it;
  [`BuildConfig`](../../rust/crates/truapi/src/stack/build_config.rs) has the
  format. Parity's configs are in [`stacks/`](../../stacks).
- `descriptor` is the descriptor copy the config names, byte for byte as
  served. When the config's link carries a key, the core verifies the copy
  under it. Only a config that does not allow reserved values may name an
  unsigned stack.

The core takes every chain it uses from the descriptor, and answers products'
chain info queries from its `chains` and `network`. The descriptor's TLD is the
one the wallet's reserved identities derive under. A config the core cannot
read, or a stack that fails its checks, makes the `TrUAPIHostRuntime`
constructor throw `NativeRuntimeConfigException.Invalid`.

Before building the runtime, read the services and contracts the app's own
features use, such as the DUB and the dotNS contracts, with
`BundledStack.launchServices(databaseDirectory)`, and pass them to each runtime
as `HostRuntimeConfig.launchServices`. Both are documented in
[config.rs](../../rust/crates/truapi/src/native/config.rs).

`HostRuntimeConfig.installationStatus` is required. It says whether this phone is the user's active installation. Only the
active phone can use NFT purses. Pass the status the app last saved, or `Unknown` if it saved none. Report each change with
`notifyInstallationStatusChanged(status)`:

| Status | When the app reports it | What the core does |
| --- | --- | --- |
| `Unknown` | It has not read which phone is active yet. | Product purse calls wait. |
| `Active` | This phone is the active one. | Runs NFT recovery, then serves purse calls. |
| `HandingOver` | The user confirmed a transfer to another phone. | Purse calls wait, and the data can be exported. |
| `Inactive(active)` | Another phone is the active one. | Purse calls wait, and NFT recovery scans every other installation again once this phone is active. |

Create the runtime before the app makes this phone the active one. A runtime that starts as `Inactive` saves the need for that
scan before its constructor returns.

In a device transfer, the old phone first reports `HandingOver`. It then calls `exportDeviceTransferData(key)` once for each
kind of core data. The new phone passes what it receives to `applyDeviceTransferData(batch)` before it becomes the active one.
The app may split a batch into several messages. Each purse must arrive before or together with its cheques. Applying a
batch twice changes nothing.

`nftMovesInFlight()` counts the NFT moves that a transfer does not carry. Warn the user about them before it starts.

### Compatibility

- **minSdk**: 29 (Android 10). Aligns with the polkadot-app-android-v2 floor.
- **AGP**: built with 8.5.2; AGP 8.5+ consumers are fine. AAR is forward-compatible with newer AGPs.
- **Kotlin**: built with 1.9.24. Newer Kotlin compilers (2.x) read 1.9 metadata fine.
- **Transitive dependencies**: `net.java.dev.jna:jna:5.14.0` (UniFFI's runtime, ~1.5MB for consumers that don't already use it), `org.jetbrains.kotlinx:kotlinx-coroutines-core:1.9.0` and `org.jetbrains.kotlin:kotlin-stdlib:1.9.24`.
- **Size**: the AAR is ~20MB, one `libtruapi.so` per ABI. An app bundle ships only the ABI the device needs, so the installed cost is ~9MB on arm64.

## Public surface

Product identities use `uniffi.truapi.ProductId`. Construct values with
`ProductId.parse("browse.dot")` or `ProductId.fromName("browse", "dot")`.
Both call Rust for validation and normalization and return `Result<ProductId>`.
The instance methods `executable(kind)` and `owner()` also return
`Result<ProductId>`. Invalid input produces a failure containing
`ProductIdException`; callers choose recovery or propagation. Kotlin owns
the resulting immutable string value; equality, hashing and display do not
call Rust. Use `.value` at text or persistence boundaries. Android navigation
uses an app-owned `Parceler<ProductId>` that restores values through `parse`.

Host callbacks and lifecycle APIs live in [`src/main/kotlin/io/parity/truapi/TrUAPIHost.kt`](src/main/kotlin/io/parity/truapi/TrUAPIHost.kt):

- `HostBridge` - callback bundle the embedding app implements. Splits device permissions, remote permissions, navigation, push, feature support, action and permission confirmations, and both storage backends.
- `HostStorage` - product-scoped read/write/clear/keys interface the host backs with its own persistence. Its methods suspend, so a backend can await disk or keystore work.
- `io.parity.truapi.HostCoreStorage` - suspending core-owned read/write/clear/keys interface for auth sessions, pairing identity and persisted permission decisions. Runtime and execution bridges that share physical storage use the same `storageIdentifier`.
- `LocalhostBridgeBootstrap` - supplies the private WebSocket endpoint to the container.
- `ContainerScriptBundle` - loads the bundled browser container for installation at document start.
- `TrUAPIHostRuntime` - process-owned runtime whose product executions share one authentication session. Open a connection per executable with `openAppExecution` or `openWidgetExecution`, which return a `TrUAPIProductExecution` holding its own token on the runtime's shared WS bridge, permission authorization and theme/preimage/chain notifications.
- `CoreRemoteConfigStore` (generated, `uniffi.truapi`) holds the typed [Remote Config](#remote-config) values shared by the app and the runtime.
- `ChatHostBridge` - native Chat storage and UI, implemented by hosts that serve the Chat modality and passed to `openAppExecution` or `openWidgetExecution`. Hosts without it pass nothing and Chat calls answer unsupported.
- Pocket - the core keeps the collection in its database: the cards in the Pocket and the newest face of each. The runtime pins the privileged products' cards on its stack's network (the `Pocket` usages of `Stack.privilegedProducts()` list them), and the host follows the collection with `pocketCards()` (pinned first, after every change), and calls `addPocketCard`, `removePocketCard` (returning `PocketCardRemoval.REMOVED`, `ABSENT` or `PRIVILEGED`) and `pocketCardFace` on the runtime. The core keeps the newest face from every Pocket card render. Like Chat, Pocket is reachable only from a Worker execution with an active session, so without `activateLocalSession` every Pocket call answers `Denied`.
- Materials - with the `MATERIALS_ENABLED` key on, `resolveMaterials(tree, context, floatFilterable)` on the runtime (a saved face or a preview), or `resolveWorkerMaterials(execution, tree, context, floatFilterable)` for a body its worker rendered (whose failures also reach the worker) returns `MaterialsResolution`: the newest materials as a `StateFlow` (`resolved`), with each `Materials` node loading, ready with its GLSL ES shaders, or plain with a reason, and `report(node, material, reason)` for a shader that did not compile or an image argument `checkMaterialImage` refused. `materialNoise(seed)` makes the body's noise image. Start resolving a new tree before closing the old one, so shared materials keep their fetch.
- `GameHostBridge` - the game-reminder surface of the host, implemented by hosts that can hold reminders and passed as `game` to `openAppExecution` or `openWidgetExecution`. The host holds one reminder per product: a `scheduleReminder` replaces the reminder the same product already holds. The core asks for no per-product consent. On every schedule the host asks the OS for the permission that delivers the reminder on that device and then for the calendar, adds the game to the calendar whatever the lead time, keeps the reminder across app kill and reboot, and drops it once the game starts. When the OS refuses the calendar or the permission that delivers the reminder, the host drops the reminder the product held and throws. The reasons are `notifications are not allowed`, `alarms are turned off` and `calendar access is turned off`, and `the app is not open to ask for alarms` when the app cannot show the exact alarm prompt. A `scheduleReminder` that throws reaches the product as a host failure carrying its reason, and one that returns gives a `HostRemindNextGameResponse` saying what the OS answered for the alarm, notifications and the calendar. Hosts without the bridge pass nothing and Game calls answer unsupported, as they do for every product but the game product, `dim2`.
- `FundingHostBridge` - the host's funding overlay, installed once with `TrUAPIHostRuntime.setFunding` before any execution opens. `presentFunding` shows the overlay for a session and answers `STARTED` or `DISMISSED`; the session stays open in the core while it suspends. The overlay reports the user's rail, asset, network and country with `selectFundingOptions`, asks for quotes of an amount with `getFundingQuote`, and hands the session over with `selectFundingProvider`, or `startFundingWhenQuoted` to start on the best quote once every provider answered. A provider asking for a screen arrives as `providerFrameRequested`; the core holds it until the host calls `openProviderFrame`, at once while the user looks at that session or once the user taps a notice, and `fundingFrameWaiting` says whether one still waits after a redraw. `presentProviderFrame` then shows the provider's App route or an external https page, answering `Returned` once it reaches its return URL; `closeProviderFrame` closes it once the provider is done, answering it `Closed`. `detectedCountry` answers the country quotes go by, without asking for a permission. The core tells the host what changed with `fundingChanged(intent, kind)`, and the host reads it back: `fundingSession`, `fundingProgress`, `fundingOptions`, `fundingQuotes`, `fundingEntries`, `fundingSummary`, `fundingHistory`, and `fundingAvailable` for `PROVIDERS`. `cancelFunding` answers what the cancel did: once money has moved it is a request, answered by an offer on the session's `cancel` that the host answers with `confirmFundingCancel`. Call `acknowledgeFundingSession` once the user has been told how a session ended. Without the bridge, Funding calls answer unsupported.
- `TopUpHostBridge`, `PaymentHostBridge`, `BalanceHostBridge` - the host's top-up, payment and balance engines, installed once on the runtime with `setTopUp`, `setPayments` and `setBalance` before any execution opens. The core checks the session, amounts, source keys and balance access, and hashes the product into every id it passes. It calls `followTopUp`, `followPayment` and `followBalance` for what it follows, and the host pushes what its engine reports through `notifyTopUpStatus`, `notifyPaymentStatus` and `notifyBalance` until the call returns or is cancelled. `requestPayment` answers `InsufficientBalance` whenever the balance is short, and the core turns that into `Rejected` for a product without balance access. A runtime without a bridge answers those calls unsupported.

Pass an existing native wallet as `nativeWallet` when constructing `TrUAPIHostRuntime`. The separate `NativeCoinageHost`
interface contains only `nativeCoinage(request)`; it is not part of `HostBridge` or product callbacks. Omitting this
optional dependency selects built-in Rust custody. A registered native service owns inventory, durable preparation,
claims and recovery even while locked, unavailable or failing: it never falls back to Rust, and product executions
cannot replace it. The callback is Host-private; outgoing memo material must not reach products or logs. The SDK
supplies this contract, not an Android native Coinage service implementation. Regenerate Kotlin and native binaries
together when updating it.

`HostBridge.currentLocale` includes the system BCP 47 language tag and actual time-zone identifier. Its default `localizeTimestamps` implementation uses `java.time` to format each instant in the requested language and zone, including daylight-saving transitions; grouping keys are Gregorian `YYYY-MM-DD`. Embeddings can observe app-language and `ACTION_TIMEZONE_CHANGED` updates and call `execution.notifyLocaleChanged`, unregistering observers on teardown. Custom language selectors must also override `currentLocale`. Direct users of generated callbacks must implement `localizeTimestamps`, either supplying a formatter or throwing `HostRejection.Rejected` when conversion is unavailable.

## Remote Config

Open one `CoreRemoteConfigStore` before starting the runtime. In builds with a debug menu, call
`CoreRemoteConfigStore.open(storage)` off the main thread. This storage implements the synchronous
`uniffi.truapi.HostCoreStorage` interface; it is not the suspending `io.parity.truapi.HostCoreStorage`
provided by `HostBridge`. Use a separate namespace so the same key bytes cannot address the runtime's slots.
Rust reads one map of device overrides from the `RemoteConfigOverrides` slot. An unreadable slot leaves Firebase
values and defaults available. Build variants without a debug menu pass `storage = null` to skip storage
and reject edits with `NativeRemoteConfigOverrideException.NotAccepted`.

Before the first read and after each activation, pass the activated Firebase strings for the keys
in `states()` to `setRemoteValues(values)`. Omit missing keys. Rust replaces the Firebase values,
ignores invalid entries and returns the override, activated value or default, in that order.
`value(key)` reads a `Bool`, `Number` or `Text` synchronously. Reads wait for a save in progress.

Subscribe with `observeChanges(observer)` before reading the initial list. On `onChange()`, read
`states()` again for each key's Firebase value, override, effective value and sensitivity. Cancel
and close the subscription when collection ends. `setOverride(key, value)` rejects a type mismatch
with `WrongType`. Saving the Firebase value or fallback removes that override. `clearOverrides()`
clears all overrides and preserves activated values. A storage error returns `NotStored` and
leaves the live values unchanged.

Pass this store to `TrUAPIHostRuntime` as `remoteConfig`. The runtime opens its database in
`HostRuntimeConfig.databaseDirectory`, a writable directory excluded from backups. If the open
fails, retry runtime creation with the same store.

## Shared product workers

Pass a `WorkerEngine` as `workerEngine` when creating the runtime. A host that runs its workers in WebViews implements it with its WebView host. Rust asks the host to start one WebView for the first claim on a product. The engine returns a `WorkerLaunch` while its coroutine opens the execution through the attempt, loads the worker module, and calls `attempt.moduleStarted()`. Rust calls `stop()` on that launch to dispose the WebView. Rust publishes the ready execution to Chat and Pocket.

A consumer calls `claimWorker(productId)` and holds the returned claim for as long as it needs the worker. The call returns `null` for a product outside the host’s stack. `claim.waitForExecution()` returns the ready execution, or `null` if the claim is released or the runtime closes first. Collect `workerExecutionState(productId)` to receive the current state and every subsequent change through shutdown. The running execution exposes Chat and render operations. `publishWorkerRendererAction(productId, action)` delivers a press to the product’s running worker, whichever execution that is. Call `claim.release()` when the consumer leaves. Releasing the same claim twice is safe. Rust requests WebView disposal when the last claim or core-held reference ends.

After `runtime.close()`, collecting `workerExecutionState(productId)` completes without emitting a state. Calls to `claimWorker`, `reloadWorker`, `publishWorkerRendererAction` and `resolveWorkerMaterials` throw `IllegalStateException`.

## Chat

A host serving the Chat modality implements `ChatHostBridge` for the worker opened by its WebView host. The bridge carries the requests of Chat Extension v2. `registerBot`, `postMessage`, `setRoomFooter` and `listRooms` have no default, and a host implements one of the two `createRoom` methods: the default three-argument `createRoom` refuses the room. The other requests have defaults for a host that does not serve them yet: the four-argument `createRoom` creates the room only with `HOST_DEFAULT_CHAT_ROOM_CONFIG`, through the three-argument one, and refuses any other configuration before it creates anything, `room` finds the room in `listRooms` and pairs a room that the product hosts with `HOST_DEFAULT_CHAT_ROOM_CONFIG`, `setRoomMetadata`, `setRoomPreview` and `deleteRoom` answer `ChatRoomChangeOutcome.UNSUPPORTED`, and `updateFeed` answers `ChatFeedOutcome.Unsupported`, which the product receives as `Unsupported`. A host that serves one of them answers `APPLIED`, or `ChatFeedOutcome.Applied` for `updateFeed`. A room the product declares nothing for is a room the host stores, with the name and icon of `createRoom` and the text input.

| Request | What the host does |
| --- | --- |
| `createRoom(roomId, name, icon, config)` | Creates or resolves the room and keeps its configuration in the same step, across restarts. A room id is unique only among the rooms of one product, so the host keeps each room under the product and the id, and never changes a room that the product does not host: a room of another product with the same id, or a room that the product takes part in as a bot. The icon is an `ImageSource` the core accepted (inline PNG, JPEG or WebP bytes of at most 64 KiB, a Bulletin CID, or a path in the product archive), or null for no icon. For a request of the earlier client, an icon that the earlier rules refuse still fails the request. Of the icons they accept, an inline PNG, JPEG or WebP image sent as a `data:` URL with a Base64 payload arrives as its bytes, and any other, such as an `https` URL, an inline GIF or AVIF image, or an image `data:` URL without a Base64 payload, creates the room without a custom icon. The default passes the icon to the three-argument `createRoom` as text, made by `chatRoomIconText`. Throw `HostChatCreateRoomException.UnsupportedConfig` for a configuration the host cannot keep, before it creates anything |
| `room` | Answers how the product takes part in the room: `ChatRoomState.Unknown` for a room the product never created, `ChatRoomState.Bot` for a room it takes part in as a bot, or `ChatRoomState.Hosted` with the configuration of the last `createRoom` of a room it hosts. The host looks the room up among the rooms of the product only, and throws when it cannot read its rooms. The core reads it once before each change to a room |
| `setRoomMetadata`, `setRoomPreview` | Replace the name, description and empty-room text, and keep, remove or replace the icon (`ChatIconChange`); and how the room shows in the chat list (sort time, pinning, badge, which can be an image, the newest message and reaction the preview line is made from, or an activity line that replaces it) |
| `deleteRoom` | Deletes the room with its messages, cache and declarations, and closes its screen. The core has not checked that the product created the room, so the host deletes only a room that the product hosts, and does nothing for any other id |
| `updateFeed` | Applies one change to the messages, a deletion included; `persist` is `true` for a room the host stores. Answers `ChatFeedOutcome.Applied`, or `ChatFeedOutcome.Refused` with the `HostChatUpdateFeedError` that names why it did not apply the change |
| `setRoomFooter` | Shows the text input, nothing, or a card that the product draws |

The core checks that the product created the room before it calls any of these, except `createRoom` and `deleteRoom`. It calls `deleteRoom` for every room except one that the product takes part in as a bot, so a room that does not exist is not an error.

```kotlin
import io.parity.truapi.*
import uniffi.truapi.ChatBotRegistrationStatus
import uniffi.truapi.ChatFeedOutcome
import uniffi.truapi.ChatFeedUpdate
import uniffi.truapi.ChatMessageContent
import uniffi.truapi.ChatRoom
import uniffi.truapi.ChatRoomConfig
import uniffi.truapi.ChatRoomFooter
import uniffi.truapi.ChatRoomParticipation
import uniffi.truapi.ChatRoomRegistrationStatus
import uniffi.truapi.ChatRoomState
import uniffi.truapi.HostChatUpdateFeedError
import uniffi.truapi.HostRejection
import uniffi.truapi.HostRuntimeConfig
import uniffi.truapi.ImageSource

// Called from a shared dispatch pool, so the backing store must be
// thread-safe, and a slow call here stalls other product executions.
class MyChatBridge(private val store: ChatStore) : ChatHostBridge {
    // The room and its configuration land in one write.
    override suspend fun createRoom(roomId: String, name: String, icon: ImageSource?, config: ChatRoomConfig) =
        if (store.putRoom(roomId, name, icon, config)) ChatRoomRegistrationStatus.NEW
        else ChatRoomRegistrationStatus.EXISTS

    override suspend fun registerBot(botId: String, name: String, icon: String) =
        if (store.putBot(botId, name, icon)) ChatBotRegistrationStatus.NEW
        else ChatBotRegistrationStatus.EXISTS

    override suspend fun postMessage(roomId: String, content: ChatMessageContent, alt: String?): String {
        if (content is ChatMessageContent.File) {
            // Declining a variant is how a host opts out of rendering one.
            throw HostRejection.Rejected("this host cannot render file cards")
        }
        return store.append(roomId, content, alt)
    }

    override suspend fun setRoomFooter(roomId: String, footer: ChatRoomFooter) = store.setFooter(roomId, footer)

    override suspend fun listRooms(): List<ChatRoom> = store.rooms()

    // How the product takes part in the room, and its configuration, in one
    // read: `Unknown`, `Bot` or `Hosted(config)`.
    override suspend fun room(roomId: String): ChatRoomState = store.room(roomId)

    override suspend fun updateFeed(roomId: String, update: ChatFeedUpdate, persist: Boolean) =
        if (store.apply(roomId, update, persist)) ChatFeedOutcome.Applied else ChatFeedOutcome.Refused(HostChatUpdateFeedError.UNKNOWN_MESSAGE)
}

val runtime = TrUAPIHostRuntime(
    bridge = bridge,
    runtimeConfig = HostRuntimeConfig(
        hostName = "My Chat Host",
        stack = bundledStack,
        databaseDirectory = context.noBackupFilesDir.resolve("truapi").apply { mkdirs() }.absolutePath,
        installationStatus = savedInstallationStatus,
    ),
    remoteConfig = remoteConfig,
    workerEngine = workers,
)
// Chat needs an active session; without one every Chat call answers `Denied`.
runtime.activateLocalSession(secret)

// In WorkerEngine.start(attempt):
val execution = attempt.openExecution(bridge, chat = MyChatBridge(store), game = null)
val endpoint = execution.startWsBridge()
val bootstrap = LocalhostBridgeBootstrap.script(endpoint.port, endpoint.token)
```

Install `bootstrap` and `ContainerScriptBundle` at document start. Once the WebView has loaded the worker module, call `attempt.moduleStarted()`. If startup fails or the WebView process exits, call `attempt.failed(reason)`. The execution can open without a session, but Chat calls answer `Denied` until `activateLocalSession` or SSO pairing completes.

The core bounds and screens the product-supplied fields it forwards — ids, names, icons, message bodies, URLs, and the
action and media counts. Ids and names are also normalized; a message body is bounded and screened but passed through
byte-for-byte, and `ChatFile.size_bytes` is product-asserted and unverified. Contextual output escaping is the host's
job.

`postMessage` receives any `ChatMessageContent` variant; throw from it for one this host cannot render. The id it returns is the correlation key `ActionTrigger.messageId` carries back, so it must name that message for as long as the host stores it. `alt` is the product's one-line description of the message, already trimmed and screened, for places that list the message rather than draw it, such as a chat list preview of a custom card. Only a custom message carries one, since every other kind previews from its own content.

The runtime answers other devices pairing with it: `notifyPairingAllowanceAllocation` and `notifyPairingFailed` are the two notices a peer gets before the answer, `establishPairing` is the answer, `resumePairing` serves the session for its whole life and belongs in its own coroutine, and `disconnectPairedHost` ends it. Only `ResponderExit.PEER_DISCONNECTED` from `resumePairing` authorises dropping the stored pairing. The host persists the peer between answering and serving, which is why those are separate calls.

Two steps around them are the host's. `establishPairing` signs its answer with this host's own SSO statement identity, so `WalletSso` has to be allocated before it runs, and the peer's device statement account has to be tracked alongside it for the peer to author into the session: `parsePairingDeeplink` reads that account out of the deeplink before any notice goes out, and a pairing that then fails untracks it again unless the device was already paired. `disconnectPairedHost` submits the notice and nothing more, so ending a pairing also means cancelling that peer's `resumePairing` coroutine and untracking its renewal account; dropping the stored pairing alone leaves both running. Which undo a failure owes is the thrown case, not the message: `Rejected` means the peer may already have been reached and its target tracked, while `UndecodableDeeplink` is refused before either happens and leaves nothing to undo.

The core prompts for nothing along the way, so asking the user is the host's too. `parsePairingDeeplink` returns the peer's `metadata` alongside it for that prompt: the host name, version, icon and platform the peer put in its QR, trimmed and stripped of the control characters and bidirectional overrides that would otherwise rewrite the prompt's own text around them, capped at 512 characters, and null where nothing renderable was sent. Safe to render is not verified: nothing signs that metadata, so a prompt built from it says what the peer calls itself, never who it is.

The `NativeAnnouncedPairing` that `notifyPairingAllowanceAllocation` returns retains the wallet activation that sent the notice, so `destroy()` it once the pairing settles, on the succeeding path as well as the failing one; wrapping the whole pairing in `use { }` covers both.

`devicePaired` on the runtime bridge reports a device that finished pairing with this signing host, carrying the `PairedSsoPeer` the pairing produced. The core has no chat of its own, so announcing the new device to the user's existing contacts is the host's to do. It fires at least once per pairing, so a device that pairs again reports again; a resumed pairing reports nothing, so the host keeps its own record of which devices it has already seen. It arrives on the thread answering the handshake, so marshal the work off rather than announcing it inline. Defaults to a no-op for a host that answers no pairing.

`currentInstallation` on the runtime bridge returns the 32-byte id of the current app installation, the one the host registers for recovery. NFT purse item keys are derived under it. Defaults to a rejection, which fails `createItems`.

`encryptedStorageRead`, `encryptedStorageWrite` and `encryptedStorageDelete` on the runtime bridge keep values encrypted at rest and out of backups, such as in encrypted preferences. The core stores secrets there that its database must not hold. A missing key reads as null; throw when the store cannot be read or a value no longer decrypts. Deleting a missing key succeeds. Defaults to a rejection, which turns off the features that need it.

`durableWorkChanged` on the runtime bridge reports whether the core has durable transactions still awaiting a verdict, starting with the state it finds at launch. While it is `true`, enqueue unique background work requiring a network connection that awaits `runDurableRecovery()`, which returns once nothing is live and throws `RecoveryException` when recovery stopped early, so the work is retried. Defaults to a no-op for a host that runs no durable work.

Once the module has started and the product has completed its handshake, `claim.waitForExecution()` returns the worker's consumer handle. Use it to publish Chat actions, notify the worker when rooms change, collect redraws with `render(request)`, and publish actions from the current tree. Request only surfaces that the product's manifest includes.

The engine can read the session's X25519 Chat identity key through `sessionChatIdentityKey()` on the execution it opened.

## SSO session handling

A host that runs its own SSO transport, with its own pairing, statement store and encryption, hands the core each decrypted message. `openSsoService` binds one paired host to the active wallet. It takes the statement account id and the encryption public key the transport answers that host with, and the core rejects the call unless both are the active wallet's own. Activating a local session again, even with the same secret, invalidates every service opened before it.

```kotlin
val service = runtime.openSsoService(
    ownStatementAccountId = statementAccountId,
    ownEncryptionPublicKey = encryptionPublicKey,
)
```

Keep one service per paired host. Call `service.handleSsoControl(message)` first for every decrypted SCALE message: a non-null outcome means the message was handled there, which is how a `Cancel` reaches a request that still waits on the user. Queue the messages it returns null for, in arrival order, for `service.handleSsoRequest(message)`. Both calls throw for a message the core cannot decode. The core neither drops redelivered messages nor answers one request at a time, so both are the host's.

`SsoRequestOutcome` says what to do next:

- `Response`: post its `message` over the same transport. A request the user refused, or one that arrived after the wallet changed, is answered this way too.
- `Disconnected`: the paired host ended the session, so drop its transport and its stored pairing.
- `Ignored`: nothing to post.

A request that needs the user suspends on the runtime bridge's `confirmUserAction` or `confirmPermission`. When the paired host withdraws it, the coroutine behind that callback is cancelled, and the host closes the prompt it opened.

`runtime.prepareDisconnectRequest()` builds the `Disconnected` message a wallet posts to end a session, and needs no active wallet. Posting it and dropping the stored pairing stay with the host.

## Architecture

```text
product app in WebView
  Public calls + private permission checks
           |
  One injected SDK client and transport
           |
           v   ws://127.0.0.1:<port>/?t=<token>
TrUAPIProductExecution.startWsBridge()
  → libtruapi.so (tokio WS server)
  → Rust dispatcher
```

The container consumes the bootstrap endpoint before product scripts run and creates one SDK connection for public calls and private permission checks. The container publishes `window.__HOST_API_TRANSPORT__`, a frame channel over that connection. The product's SDK builds its own client over it, so frames are encoded by the `@parity/truapi` the product ships, and keeps that client across socket replacement. Calls and subscriptions the host may have started fail without replay. Calls not yet sent go out on the replacement socket.

Android intercepts HTTP requests natively, including scripts and images, and calls `execution.authorizeRemotePermission`
on the same Rust permission service used by the SDK. This shares grants and consumes “Allow once” only once. Approval
covers the initial URL and any redirects it follows; redirect destinations are intentionally not checked separately. The
container uses `nativeHttp: true` to avoid checking fetch and XHR again in JavaScript. Both product pages and hidden
worker WebViews use this path.

The main frame retains `window.__HOST_WEBVIEW_MARK__` for deployed products that use it to select native navigation or
storage. New products should use the SDK's container detection.

The Rust core handles the wire protocol directly. Outbound responses and host-side capability callbacks (`navigateTo`, `pushNotification`, `cancelNotification`, `devicePermission`, `setExpandedCardCovered`, `turnExpandedCard`, `remotePermission`, `authStateChanged`, core storage, chain JSON-RPC, `confirmUserAction`, `confirmPermission`, preimage lookup, theme, `featureSupported`, `storage`) reach the embedder through `HostBridge`. Bulletin preimage build/sign/submit now happens inside the core, so the host only serves `lookupPreimage`.

## Permissions split

The core's `Permissions` platform trait has two methods, and so does the bridge:

- `devicePermission(product, request)` - OS-scoped grants (camera, mic, location, push). `request` is a typed
  `HostDevicePermissionRequest`.
- `remotePermission(product, request)` - per-product capabilities. `request` is a typed `RemotePermission`.

`product` is the requesting execution's `ProductExecutionConfig`.

Both return `PermissionDecision` (`ALLOW_ONCE`, `ALLOW_ALWAYS`, or `DENY`). Preserve the choice so the core can consume one-use grants without persisting them. OS refusal after app consent should throw rather than record a product denial. `TrUAPIProductExecution.permissionAuthorizationStatus` resolves the current execution's authorization (including the OS gate); settings instead use the process-wide `TrUAPIHostRuntime.permissionAuthorizations(productId)` and suspending `setPermissionAuthorizationStatus(productId, request, status)`. Settings work without opening an execution and preserve product+request, account-neutral authority.

The merged 0.26 surface retains process-owned permission administration and revocation,
Chat and profile authority reviews, JAM peer grants and receiving callbacks alongside
the release's balance-access prompt, payment/scanner adapters and durable recovery.
Worker attachment carries both its Chat bridge and the permission-revocation callback;
a revoked worker releases its WebView and execution rather than continuing with stale authority.

The browser container checks product consent before opening WebSockets or requesting camera and microphone access. After
installing it, the WebChromeClient media callback should check only the Android OS permission, so it does not consume
product consent twice.

To disable WebRTC, await `runtime.setPermissionAuthorizationStatus(productId, request, DENIED)` with a remote `WebRtc` request **before opening** the product execution. Deny/reset invalidates pending prompts and one-use grants and closes the product's existing executions; reopen a fresh execution when the user launches it again. Other products remain open. An explicit `AUTHORIZED` settings choice updates the same authority.

The vendored Android host retains its native HTTP checks for fetch, XHR and subresources. Its installer adds
`nativeHttp: true` to the private bootstrap configuration in every frame before the container runs, disabling duplicate
JavaScript HTTP checks. Embedders without native HTTP enforcement must leave this flag unset.

Identity and account access reviews use `confirmPermission(review)`, which also returns `PermissionDecision`. Override
it to preserve Allow once. Its compatibility default maps `confirmUserAction`'s Boolean approval to `ALLOW_ALWAYS`;
signing and other single-action reviews continue to use that Boolean callback.

### Native permission settings and legacy migration

Implement `HostCoreStorage.keys()` by enumerating the existing core namespace in the real persistent backend, not a separate grant index. The default throws unsupported. Implement `HostBridge.permissionAuthorizationsChanged(productId)` on the process bridge and notify settings observers; every core write, including decisions from native prompts, reaches this callback. After invalidation, check `execution.isClosed()` and dispose that execution's WebView/media resources without automatic renderer recovery. A socket disconnect alone does not stop capture.

The Android application's permission repository imports Room rows through `importPermissionAuthorizations` before opening an execution or reading settings. Import only fills absent canonical decisions; a stored deny or reset tombstone cannot be resurrected by an old Room grant. Legacy reads and both settings toggle directions use canonical records, including balance access through `RemotePermission.BalanceAccess`. Historical multi-domain records retain their bundle identity rather than turning a bundle denial into per-domain denials. Malformed or unmappable records fail visibly instead of disappearing from settings.

Legacy prompts capture `permissionAuthorizationRevision` before waiting for the user and persist through `setPermissionAuthorizationStatusIfCurrent`; a false result rejects a late answer. One-use legacy grants are invalidated on process notifications. Revocation errors propagate to settings and leave the displayed persistent decision unchanged; there is no optimistic success. These are native host administration APIs, not new guest wire methods.

Title each prompt with the product `confirmationAskingProduct(review)` returns, so every host names the same product for the same review. It is null only for a relayed signature with the wallet's identity account, which names no product.

## Device encryption key

The core keeps this device's X25519 encryption key. Chat and device sync encrypt with `deviceEncryptionKey()`, and `SessionUiInfo.deviceEncPublicKey` carries its public key on every `AuthState.Connected`. The core generates the key on first read.

A host that announced a key of its own before the core kept one passes it as `HostRuntimeConfig.deviceEncryptionKey`. The core adopts it before the local session activates, so contacts addressing that key stay reachable, and the host can delete its own copy once the runtime is built.

A device that takes over another device's key in a device transfer calls `replaceDeviceEncryptionKey(secret)` while it runs. The core stores the key, `deviceEncryptionKey()` returns it from then on, and an active session's `AuthState.Connected` is announced again with the new public key. The core keeps no copy of the previous secret, and the host app has to unregister hosts paired under the previous key so they pair again. Hosts paired with the device it replaces keep that device's key, which this device now holds.

## Statement-store allowance renewal

Statement-store allowances are granted per period, so a host has to re-register the accounts it wants to keep writing.
They are not revoked the moment the period ends: `Resources.StmtStoreGraceWindow` keeps an ended period's allowances
active until cleanup catches up, 48 hours on `paseo-next-v2`. The core owns the ledger and the registration; the app
owns only the schedule.

Record the accounts to keep allowed. This needs an active session, so call it after `activateLocalSession` or after
pairing, not at construction:

```kotlin
runtime.trackStatementRenewalTargets(
    listOf(
        StatementRenewalTarget.WalletSso,
        StatementRenewalTarget.Account(deviceStatementKey, "device"),
    ),
)
```

The ledger persists across launches, and an entry is dropped when the identity that promised it changes. `WalletSso` and
`ProductStatementAllowance` are derivation recipes and survive that; `Account` carries a fixed account id and does not.
A dropped target is listed in `report.pruned`, which is how a host learns to re-track one and keep renewal covering it.
Re-tracking is idempotent, so the safe habit is to re-track the full set after every identity change rather than trying
to reason about what survived.

`statementRenewalTargets()` lists what the ledger holds, in the order it was tracked. It needs no active session, so a
`WorkManager` worker can read it on a cold start before deciding whether the pass is worth running. Each entry carries
an `owner`: a recipe has none and resolves under whichever identity is active, while a fixed account records the root
key that promised it. `statementRenewalOwnerKey()` returns that key for the active identity, and needs a session. An
entry whose owner is that key, or which has no owner, is one the next pass will renew; any other is one it will prune.

`untrackStatementRenewalAccount(accountId)` drops one fixed account and reports whether the ledger held it. It is scoped
to the active identity and so needs a session, and it never removes an entry another identity promised. A stale entry
does not deny you a slot forever, since registration replaces the oldest slot past its cooldown once a period is full,
but it does cost an allocation attempt every period and keeps churning the slot table, which is what untracking it
saves.

Only `Account` can be untracked. `WalletSso` and `ProductStatementAllowance` are recipes with no removal path, so a
product you no longer run keeps being resolved and renewed until the promising identity changes.

Then run a pass from a `WorkManager` worker. It submits extrinsics and blocks until they are included, so keep it off
the main thread. It needs an active session too, which is the whole difficulty here: a worker on a cold start has none
until you restore one, and the pass then fails with the bare reason `Disconnected`. Restore the session first, and read
that reason as "not ready" rather than as a renewal failure. `startStatementAllowanceRenewal()` does not need this care,
since its loop skips a tick with no session and retries.

```kotlin
val report = runtime.renewStatementAllowances()
report.outcomes.forEach { Log.i(TAG, "${it.label}: ${it.status}") }
report.pruned.forEach {
    // Promised by a previous identity and discarded; re-track to keep it renewed.
    Log.w(TAG, "dropped: $it")
}
if (report.slotsExhausted) {
    // Every slot for this period is taken and none was replaceable.
}
```

One scheduled pass per period is enough, with room to spare: an allowance stays usable for
`Resources.StmtStoreGraceWindow` past its boundary, which is 48 hours on `paseo-next-v2`, so a missed run is recoverable
rather than fatal. `nextStatementRenewalDelay()` reports the in-process loop's retry cadence, capped at an hour; a
worker scheduling one run per period should read a value under an hour as the boundary approaching rather than waking
hourly.

### Answering the scheduler

A pass reports per target and only throws when it could not run at all, so decide from the report rather than from the
absence of an exception:

- every status `Registered` or `AlreadyAllocated`: `Result.success()`.
- any status `Failed`: `Result.retry()`. The grace window means the retry can wait for the worker's own backoff rather
  than a tight loop.
- any status `SkippedExhausted`, or `report.slotsExhausted`: `Result.success()`. Retrying cannot free a slot, only time
  or a replacement can, so a retry here only burns the worker's budget. It does mean an allowance went unrenewed, so
  tell the person rather than only logging it.
- an exception carrying `Disconnected` before a session is restored: not ready rather than failed. Restore a session and
  let the next run take it.

Scheduling is one of three layers, and only the first needs the OS:

1. a `WorkManager` run, which is the only one that covers an app nobody opens.
2. a pass on session activation, which covers an app somebody does.
3. on-demand allocation, which registers a product's own account for the current period when that product asks for a
   statement-store allowance and none is held. That covers the asking product, not the rest of the ledger, so it narrows
   the window rather than closing it.

`lastStatementRenewalReport()` returns the most recent pass the in-process loop ran, or `null` if none has, which is
"not yet" rather than healthy. The loop returns nothing to its caller, so this is where a host driving it reads what it
achieved; checking on resume is enough to catch an exhausted period. A direct `renewStatementAllowances()` hands back
its own report and does not write here.

`startStatementAllowanceRenewal()` runs the same pass on an in-process loop instead, for a host that stays resident. A
pass has no cancellation, so several targets can outlast a constrained worker budget; targets registered before the
process is killed are not lost and read back as already allocated.

An account id must be exactly 32 bytes. Anything else is rejected where the bindings convert it, before any chain work happens.

## Example

> **Threading.** The runtime and each product execution read `HostBridge.coreStorage`
> when they are created, possibly on the UI thread. Return an existing backend without
> I/O or exceptions. Product and runtime core storage methods suspend. Open the
> separate Remote Config store and save overrides off the UI thread.
>
> Bridge callbacks can run on background threads. Use `Dispatchers.Main` or a main-thread `Handler` for
> navigation, prompts and `WebView` access. A suspending callback can wait for a user's decision while
> other TrUAPI traffic keeps flowing. Synchronous callbacks such as `authStateChanged` must return promptly.

```kt
import android.os.Handler
import android.os.Looper
import android.util.Base64
import android.webkit.WebView
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import io.parity.truapi.ContainerScriptBundle
import io.parity.truapi.HostBridge
import io.parity.truapi.HostCoreStorage
import io.parity.truapi.HostStorage
import io.parity.truapi.LocalhostBridgeBootstrap
import uniffi.truapi.BundledStack
import uniffi.truapi.CoreRemoteConfigStore
import uniffi.truapi.HostRuntimeConfig
import uniffi.truapi.ProductExecutionConfig
import uniffi.truapi.ProductId
import io.parity.truapi.TrUAPIHostRuntime
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import uniffi.truapi.AuthState
import uniffi.truapi.HostFeatureSupportedRequest
import uniffi.truapi.HostThemeSubscribeItem
import uniffi.truapi.ThemeName
import uniffi.truapi.ThemeVariant
import uniffi.truapi.HostDevicePermissionRequest
import uniffi.truapi.RemotePermission
import uniffi.truapi.UserConfirmationReview
import uniffi.truapi.PermissionDecision
import uniffi.truapi.HostPushNotificationRequest

class MyStorage : HostStorage {
    private val map = mutableMapOf<String, ByteArray>()
    override suspend fun read(key: String) = map[key]
    override suspend fun write(key: String, value: ByteArray) { map[key] = value }
    override suspend fun clear(key: String) { map.remove(key) }
    override suspend fun keys(prefix: String) = map.keys.filter { it.startsWith(prefix) }
}

// Core-owned storage: the bytes remain opaque. Back it with real persistence;
// writes/clears must finish durably before returning. The SDK serializes all
// callbacks and implements cancellation-safe CAS plus cross-core refreshes.
// Every adapter sharing a physical store/prefix MUST use the same identifier.
// This process-wide in-memory store is shown only for brevity.
class MyCoreStorage : HostCoreStorage {
    override val storageIdentifier = "example-process-memory"
    private companion object {
        val map = java.util.concurrent.ConcurrentHashMap<String, ByteArray>()
    }
    private fun k(key: ByteArray) = Base64.encodeToString(key, Base64.NO_WRAP)
    override suspend fun read(key: ByteArray) = map[k(key)]
    override suspend fun write(key: ByteArray, value: ByteArray) { map[k(key)] = value }
    override suspend fun clear(key: ByteArray) { map.remove(k(key)) }
    override suspend fun keys() = map.keys.map { Base64.decode(it, Base64.NO_WRAP) }
}

class MyBridge(private val webView: WebView) : HostBridge {
    private val main = Handler(Looper.getMainLooper())

    override val storage = MyStorage()
    override val coreStorage = MyCoreStorage()

    override suspend fun navigateTo(url: String) {
        withContext(Dispatchers.Main) { /* startActivity(Intent(ACTION_VIEW, Uri.parse(url))) */ }
    }

    override suspend fun pushNotification(request: HostPushNotificationRequest): UInt {
        val id = 1u
        withContext(Dispatchers.Main) { /* show request.text / request.deeplink */ }
        return id
    }

    override fun cancelNotification(id: UInt) {
        main.post { /* cancel notification */ }
    }

    override suspend fun devicePermission(
        product: ProductExecutionConfig,
        request: HostDevicePermissionRequest,
    ): PermissionDecision {
        // Awaited by the core: present the prompt for the requested capability
        // (CAMERA, MICROPHONE, ...) and suspend until the user decides. Other
        // TrUAPI traffic keeps flowing while suspended.
        return withContext(Dispatchers.Main) { /* show prompt; */ PermissionDecision.DENY }
    }

    override suspend fun remotePermission(
        product: ProductExecutionConfig,
        request: RemotePermission,
    ): PermissionDecision = PermissionDecision.DENY
    override suspend fun featureSupported(request: HostFeatureSupportedRequest): Boolean = false

    // Core-owned auth state stream: render AuthState.Pairing as the pairing
    // QR sheet, connected/disconnected as the account badge, and login-failed
    // as a retryable error, unless its kind is
    // LoginFailureKind.NoFreeAllowanceSlots, which is unlikely to succeed
    // before the period rolls over, so retry should not be the primary action.
    override fun authStateChanged(state: AuthState) {
        main.post { /* render the state */ }
    }

    override fun chainConnect(genesisHash: ByteArray): UInt? {
        val id = 1u
        main.post { /* open JSON-RPC connection, forward responses via runtime.notifyChainResponse */ }
        return id
    }

    override fun chainSend(connectionId: UInt, request: String) {
        /* send JSON-RPC request on the host connection */
    }

    override fun chainClose(connectionId: UInt) {
        /* close host connection */
    }

    // Switch on the action review variant (SignPayload / SignRaw / CreateTransaction /
    // ResourceAllocation / AccountAccess / ...) to render the prompt with its
    // typed fields.
    override suspend fun confirmUserAction(review: UserConfirmationReview): Boolean {
        return withContext(Dispatchers.Main) { /* show prompt; */ false }
    }

    override suspend fun confirmPermission(review: UserConfirmationReview): PermissionDecision {
        return withContext(Dispatchers.Main) { /* show permission prompt; */ PermissionDecision.DENY }
    }
}

val webView: WebView = existingWebView
val bridge = MyBridge(webView)
val runtimeConfig = HostRuntimeConfig(
    hostName = "My Host",
    hostIcon = "https://host.example/icon.png",
    stack = BundledStack(
        config = webView.context.assets.open("stack.build.json").use { it.readBytes() },
        descriptor = webView.context.assets.open("stack.json").use { it.readBytes() },
    ),
    databaseDirectory = webView.context.noBackupFilesDir.resolve("truapi").apply { mkdirs() }.absolutePath,
    installationStatus = savedInstallationStatus,
    // Optional: activate a local signing session from host-held BIP-39 entropy
    // (no SSO pairing). Omit for the QR pairing flow.
    localSessionSecret = null,
)
val remoteConfig = CoreRemoteConfigStore.open(storage = null)
val runtime = TrUAPIHostRuntime(bridge, runtimeConfig, remoteConfig, workerEngine = workers)
check(WebViewFeature.isFeatureSupported(WebViewFeature.DOCUMENT_START_SCRIPT)) {
    "WebView lacks DOCUMENT_START_SCRIPT"
}
val container = ContainerScriptBundle.load(webView.context)
val execution = runtime.openAppExecution(
    bridge = bridge,
    productId = ProductId.parse("my-product.dot").getOrThrow(),
)
val endpoint = execution.startWsBridge()

// Call these from host/platform observers so native subscriptions see updates
// after their immediate current item.
execution.notifyThemeChanged(HostThemeSubscribeItem(ThemeName.Default, ThemeVariant.DARK))
execution.notifyPreimageChanged(preimageKey, preimageBytesOrNull)
runtime.notifyChainResponse(chainConnectionId, jsonRpcResponse)
runtime.notifyChainClosed(chainConnectionId)

// Install before loading: evaluateJavascript targets the current document,
// which loadUrl replaces. Only the product main frame receives its endpoint;
// every frame needs the container so child frames cannot bypass its gates.
val bootstrap = LocalhostBridgeBootstrap.script(endpoint.port, endpoint.token)
main.post {
    val productUrl = "https://your-product.example/"
    WebViewCompat.addDocumentStartJavaScript(
        webView,
        "if (window === window.top) {\n$bootstrap\n}",
        setOf("https://your-product.example"),
    )
    WebViewCompat.addDocumentStartJavaScript(webView, container, setOf("*"))
    webView.loadUrl(productUrl)
}

// On logout:
runtime.disconnect()
```

## Native Media

Pass a host-owned `NativeMediaCallbacks` backend as `media` when opening an execution.
The Android application implements capture, SDP/ICE negotiation and video composition natively;
products receive session handles and call state, never tracks or connections.
Media uses prototype wire trait 218 and host-owned direct-first ICE with optional TURN fallback.
Trusted hosts may learn peer addresses; product APIs never expose addresses, SDP or ICE candidates.
Missing or failed TURN provisioning yields an empty credential list rather than refusing calls;
direct calls also work without STUN.
The Android application uses its existing encrypted core store for durable policy writes and cross-execution refreshes.

The Android `NativeMediaPeerInstrumentedTest` runs without STUN or TURN by default and
asserts direct candidates while exercising receive-only negotiation and camera renegotiation.
An optional owned TURN fixture can be supplied with `mediaTurnUrl`, `mediaTurnUsername`
and `mediaTurnPassword` instrumentation arguments
(for Gradle, `-Pandroid.testInstrumentationRunnerArguments.<name>=<value>`).
This adds server coverage without forcing relay-only ICE. `NativeMediaJniInstrumentedTest`
exercises the offline trait-218 callback path without TURN or an account.

## The cdylib

The released AAR bundles `libtruapi.so` for all three ABIs under its `jni/` directory; JNA loads it from there without any consumer setup.

When iterating on the core from a source checkout instead of the published artifact, cross-compile into this module's
`jniLibs` with:

```bash
make android-jni    # needs cargo-ndk, the NDK, and the three Android rust targets
```

Ordinary `cargo build -p truapi` produces only the Rust library. `make android-jni` runs `cargo ndk` with `rustc -p truapi --lib --crate-type cdylib --release` to produce `libtruapi.so` for each ABI. Custom native build integrations must likewise request `cdylib` explicitly rather than relying on `cargo build`. `make uniffi-kotlin` requests a host `cdylib` with the unstripped `codegen` profile for binding generation.

## Maintainers: cutting a release

Include `@parity/android-host <version>` in the `release:` PR title, the same flow the npm packages and the iOS host
use. On merge, `release.yml` calls `release-android.yml` for the release commit, which cross-compiles the cdylib for all
three ABIs, regenerates the Kotlin bindings via the `codegen` cargo profile, and publishes
`io.parity:truapi-host-android:<version>` to GitHub Packages.

A manual `release-android` run with a version input reaches the same workflow, as an escape hatch. There is deliberately
no tag trigger: a tag push cannot use `release.yml`'s gate on green CI, so it would be an unverified path to the
registry.

The version lives only in the release subject. Nothing in the tree records it, so there is no committed version to keep
in sync.

For local development, publish into `~/.m2`:

```bash
make android-jni            # optional: bundle the cdylibs into the local AAR
make android-publish-local
```

The artifact lands under `~/.m2/repository/io/parity/truapi-host-android/0.0.0-local/`; consumers pointing at
`mavenLocal()` resolve it as `io.parity:truapi-host-android:0.0.0-local`.

## Regenerating the UniFFI bindings

The ignored Kotlin bindings under `src/main/kotlin/generated/uniffi/` are produced from the workspace
`uniffi-bindgen-cli`. Regenerate them before building or publishing the Android host package:

```bash
make uniffi-kotlin
```

`make uniffi-kotlin` builds the host cdylib with the `codegen` profile and runs the generator. The `codegen` profile is
required because uniffi-bindgen scans the cdylib's exported metadata symbols, which the `release` profile strips — a
plain `--release` build produces a stripped library and no bindings. (`make uniffi` regenerates the Swift bindings; use
`make uniffi-kotlin` for Android.)

No CI job compiles this package. After changing `TrUAPIHost.kt` or the UniFFI surface it wraps, run `make android-check`
locally — it regenerates the Kotlin bindings and compiles the module against them.
