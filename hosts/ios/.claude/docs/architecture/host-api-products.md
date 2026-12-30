# Products & Host API Architecture

## Overview

Products are web mini-apps running in a WKWebView, bridged to native iOS via a JavaScript-to-Swift interface. The Products module (33 sub-modules) handles product discovery, display, and interaction.

## Three-Tier Architecture

```
Products (UI)  →  HostApi (JS↔Swift bridge)  →  ChatExtension (messaging integration)
```

1. **Products** — WKWebView container, product lifecycle, account management
2. **HostApi** — the TrUAPI core serves product requests over a localhost ws-bridge
3. **ChatExtension** — integration with chat for product-related messages

## Key Components

### Products Package (`Packages/Products/`)
- Product account models
- WebView JS bridge implementation
- Product container with `product-container/` web resources

### Module (`Modules/Products/`)
- 33 sub-modules for various product screens and flows
- `Modules/SPA/` — Smart Proposal Agent product
- `Modules/SPAMoreActions/` — SPA additional actions

## Host API Bridge

The HostApi allows web products to:
- Access wallet/account information
- Request transaction signing
- Send/receive chat messages
- Access device capabilities (camera, etc.)
- Navigate within the app

### Rules for Host API

1. **One WebView owner per runtime** — never share a WebView instance across products
2. **RFC-first for new host calls** — new JS→Swift bridge methods require design review
3. **Permission model required** — products must declare required capabilities
4. **Deep links supported** — products can be opened via deep links (see `AppConfig` deep link definitions)
5. **Parse parameters into typed models at the boundary** — when receiving JS bridge params, parse into a Swift model immediately (e.g., `ScheduledNotificationRequest`), don't pass raw dictionaries deeper
6. **WebView features MUST have proper VIPER modules** — even for WKWebView-based features, create a full VIPER module. Business logic and async tasks go in the Interactor, NOT the Wireframe
7. **Configuration URLs in AppConfig** — all product URLs, API endpoints go in `AppConfig`, not hardcoded in ViewFactory or module code
8. **Product account paths carry the index as a hex segment** — `//product//{productId}/{index}`
   renders the 32-byte index via `DerivationIndex32.asPathSegment()` (the junction parser maps a
   hex segment straight to the raw chain code). Build paths via `ProductAccountId.derivationPath()`
   / `ProductDerivationPath` (KeyDerivation) — never hand-format the index segment or feed a
   numeric index into a path.

## Product Runtimes

Every product runs on the TrUAPI core: it serves product requests over a localhost
ws-bridge, in every build configuration. There is no runtime flag and no second runtime.

Layout under `polkadot-app/Modules/Products/`: `ProductRuntimeProtocol.swift` at the root
defines the runtime protocols (+ the SPA factory protocol); `Chat/Rust/` and `SPA/Rust/`
hold the per-surface runtimes, and `Chat/ChatProductEngineFactory` assembles a worker's engine.
Shared rust infrastructure lives in `TrUAPI/`: `RustRuntimeEnvironment` +
`RustRuntimeSessionParams` (per-runtime core assembly), `RustRuntimeBridge`
(HostCallbacks), `TrUAPIConfirmationPresenter`, `Connection/` (per-lease raw socket pool
`TrUAPIV2SpecConnectionPool` + the `TrUAPIChainConnecting` seam), `Storage/` (`TrUAPILocalStorage`), and `Preimage/`
(`TrUAPIPreimageCache`). The rust core itself is the `TrUAPIHost` SPM package from the enclosing trinity-user-agents tree. The
debug playground lives in `Modules/DebugSettings/` (`TrUAPIPlaygroundViewFactory`,
presented by `DebugSettingsWireframe.showTrUAPIPlayground(from:)`), and assembles its SPA
view via `SPAViewFactory.createRustView`; it runs the production session (root entropy +
settings username) — there is no env-var/e2e launch contract. `Modules/SPA/` keeps just
the VIPER screen and web-view helpers — no runtime code.

Rules:

1. **Runtimes are assembled at creation time, per call.** SPA uses
   `SPARuntimeFactoryProtocol.createRuntime(for productId:)` (the factory is per-view: it
   carries `SPAConfiguration`, resolver, scheme handler proxy, routers); chat runtimes
   (`TrUAPIChatHandler`) are built by `ProductBotFactory.create(resolved:)`, which builds no
   bot while the Pocket's workers are not running. There is no session/handle
   entity: each creation assembles core + bridge + connection pool + ws-bridge via a
   fresh `RustRuntimeEnvironment`. The core underneath is one per app process: `TrUAPIHostRuntimeProvider`,
   held by `CoreModule`, builds it off the main thread and keeps it, with the payments, the backed-up
   installation and the contacts observer it was made with, until a factory reset drops the core. Payment calls
   made while no Dashboard session runs reach the throttled coinage: those that need its denomination context wait
   for the next setup. Never call the core's `shutdownProductWorkers()` between sessions: it is permanent, so no
   worker could start in the next one. A session gives its workers back by stopping its chat bots and the Pocket. At app startup, before any core exists, only the core's
   Remote Config store is opened (rule 9).
2. **The runtime owns setup and teardown.** `SPARuntimeProtocol.start(with engine:)`
   activates the local session and starts the localhost ws-bridge
   (`CoreModel.startSession()` — creation via `makeRustCore` is side-effect free), resolves
   content, publishes the scheme handler, builds and injects the scripts with the fresh
   bootstrap, and returns the page URL; `dispose()` destroys the engine and tears down the
   rust core. Interactors only coordinate: create runtime, `attach(presentationView:)`,
   start, forward URL/error.
3. **Rust pieces sit behind protocols.** Runtimes hold `TrUAPIHostCoreProtocol`
   (TrUAPIHost package) + `TrUAPIChainConnecting` and call `stopWsBridge()` /
   `closeAll()` once on `dispose()` (idempotent). Runtimes are actors: `dispose` flips
   `disposed` before its first await and `start` re-checks it after every await, so a
   start superseded by dispose can never re-activate the session. There is NO deinit
   teardown — the reference holder must call `dispose()` before releasing a started
   runtime (holders enforce it from their deinit via `Task { [runtime] in … }`; a debug
   assert fires on a started-but-undisposed drop). Unit tests mock both protocols — the
   Rust cdylib never boots in unit tests — and must dispose any runtime they started.
4. **Session data lives in the environment.** `RustRuntimeEnvironment.sessionParams`
   (`RustRuntimeSessionParams`: secret + `liteUsername`) is resolved fresh each time the
   environment is built — per runtime creation (root entropy + settings username in
   production; the playground uses the same). No override types, no activation
   branching, no startup-frozen session data.
5. **Shared rust-runtime JS ships inside the TrUAPIHost package** — the bundled lockdown
   container behind the public `ContainerScriptBundle.load()` accessor. Its TypeScript
   source and esbuild live in the truapi repo, not in this one.
6. **Routers are consumed through `ProductRoutersFacadeProtocol`.** One facade instance per
   context, composed via `ProductRoutersFacade.chatExtension()` / `.sso()` /
   `.spa()` — never pass router parameter lists. The facade exposes signing,
   navigation, permission, top-up, payment, create-proof prompt, sign-vrf prompt,
   allowance prompt, and statement-sign prompt routers; one `setPresentationView` fans the
   anchor out to all of them. Rust-core user confirmations
   (`TrUAPIConfirmationPresenter`) resolve through the same facade: signing reviews
   (signPayload/signRaw/createTransaction) present the confirm-only `ProductsSignConfirm`
   sheet via the signing router (the rust core signs after approval). That sheet is
   wallet-free: `ProductsSignConfirmModelFactory` renders the review (call decode via the
   shared `PolkadotSigningCallRenderer`, details JSON, `<Bytes>`-wrapped raw payload) with
   no account/wallet resolution, and falls back to raw hex when a call can't be decoded —
   the user reviews the raw bytes before approving, so the "never fall back to raw
   silently" rule (which guards the actual signing path) does not apply to this display.
   Statement signing
   uses the statement-sign prompt router, identity/account-access/alias reviews
   reuse the permission prompt (prompt-only — nothing is persisted, the core owns
   permission memory), and proof/allowance/VRF reviews reuse their own prompt routers.
   Rust-side cancellation of a pending confirmation resolves false immediately; an
   already-presented prompt stays up and its late decision is discarded.
   No router presents on `topmostViewController`: every routing protocol has
   `setPresentationView`, and prompts deliver denial/rejection when no view is attached.
   The SPA runtime factory receives the view (`setPresentationView`) and anchors the
   routers on every `createRuntime` — interactors never see the view; chat runtimes
   forward `attach(presentationView:)` to their facade; the SSO facade is owned by
   `CoreModule`'s runtime provider, and `SSOTruAPICoordinator` binds its view when
   `MainTabBarViewFactory` attaches one through `serviceCoordinator.signInHostCoordinator`
   (prompts arriving before the tab bar exists deny).
7. **Scripts come from `RustRuntimeScriptsFactory`** (`TrUAPI/`), which loads the TrUAPI
   bundle directly. Bootstrap-before-container script ordering is load-bearing.
8. **One `chain_connect` = one node socket.** `TrUAPIV2SpecConnectionPool` backs every core
   lease with its own `ChainSocket` (from `ChainRegistryProtocol.makeChainSocket`). The host
   never multiplexes leases onto a shared engine, never rewrites request or subscription ids,
   never resends after a reconnect and never hides one: every transport death (connect failure or
   timeout, peer close, error, missed ping, foreground expiry) is reported once via `chainDidClose`,
   whenever it happens, and the core rebuilds on a fresh `chain_connect`. A lease the core releases
   (`chain_close`) ends silently. Backgrounding by itself closes and probes nothing, so the pool
   gives products no reason to retry against an app about to be suspended; a socket that really
   dies while the app keeps running in the background (calls, background tasks) is still reported.
   On `willEnterForeground` the pool revalidates every socket that lived through the background:
   past `ResumePolicy.expiryThreshold` it `expire()`s all of them, otherwise it
   `probe(timeout:)`s each and only silent ones close (`.livenessTimeout`).
9. **Remote Config values are read from the core's store.** `FirebaseApplicationService.shared`
   owns one `CoreRemoteConfigStore`. In builds with a debug menu it passes a `CoreStorageBackend`
   over `TrUAPILocalStorage.createCoreLocalStorage()` to Rust. Rust restores the override map
   from a host-global slot in UserDefaults. Other builds pass `nil` and skip override storage.
   Firebase forwards its activated values before the service returns and after each activation.
   It sends only the keys in `states()` that Firebase holds. Hosted unit tests skip the initial
   forward because the Swift Testing pool can starve the thread loading the Firebase cache.
   After the first successful sync, `FirebaseFacade` activates every real-time update the SDK
   fetches. It serializes activations with scheduled fetches. After migrations,
   `AppSharedInitializer` starts `ChainSyncService` observing Rust changes. The service waits
   for the first valid app configuration, then syncs when the effective `chains_v2` or the chain facts change.
   Factory reset pauses sync and waits for pending writes before deleting the stores.
   The next valid fetch rebuilds the registry even if the chain data is unchanged.
   App code reads each `CoreRemoteConfig` case through `CoreRemoteConfigStoreProtocol`
   (`isOn`, `number`, `text`). The debug menu observes Rust changes. Clearing overrides and
   factory reset both call `clearOverrides()` so the current process also drops its overrides.
   `TrUAPIHostRuntimeProvider` passes the same store to the runtime. Only runtime startup
   prepares the database directory and opens SQLite. A failed runtime start can retry without
   opening another store. See `docs/PUBLISHING.md` for the debug screen and Remote Config keys.

## Seams

| Seam                          | Where                                    | When to touch                        |
|-------------------------------|------------------------------------------|--------------------------------------|
| Payment approval              | `Modules/Products/PaymentRequest/`       | Changing who sees the payment sheet |
| Funding overlay and history   | `Modules/Funding/`                       | The Add/Withdraw sheet the core's funding sessions start from, provider screens, the CASH card's funding history (read from the core with `fundingHistory()`) |
| Product module sub-modules    | `polkadot-app/Modules/Products/`         | Adding new product screens           |
| Deep link handlers            | `AppConfig/AppConfig.swift`              | Adding product deep links            |
| SPA module                    | `polkadot-app/Modules/SPA/`             | Smart Proposal Agent changes         |
| DotNs contract reads          | `Packages/Products/Sources/Products/DotNs/ReviveDotNsContractApi.swift` over `Revive` (architecture/revive.md) | Resolver / registry lookups, cache policy |
| Product runtimes              | `polkadot-app/Modules/Products/{Chat,SPA}/Rust/` | Changing runtime lifecycle |

## Anti-Patterns

| Anti-pattern                              | Do instead                                    |
|-------------------------------------------|-----------------------------------------------|
| Sharing WebView between products          | One WebView owner per product runtime         |
| Adding host API methods without review    | RFC-first approach for new bridge methods     |
| Hardcoding product URLs                   | Use configuration/remote config               |
| Direct native calls from JS              | Go through the HostApi bridge layer            |
