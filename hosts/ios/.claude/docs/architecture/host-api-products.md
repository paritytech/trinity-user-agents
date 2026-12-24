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
   fresh `RustRuntimeEnvironment`. Nothing rust-related is built at app startup.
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
   forward `attach(presentationView:)` to their facade; the SSO facade is owned by the
   TrUAPI runtime provider, and `SSOTruAPICoordinator` binds its view when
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

## Materials in chat cards

The core resolves the `Materials` nodes of a message or room footer tree and writes their Metal shaders. `Packages/Materials` compiles and draws them, as it does for Pocket card faces.

- Each message card gets a `MaterialsFace` with its first tree that holds a `Materials` or `Touch` node, made by `MaterialsFaceFactory` for `RenderContext.chatMessage`. The room footer card gets one the same way, for `RenderContext.chatRoomFooter`. It resolves through the shared runtime, so a node that falls back to Plain is not reported to the product.
- `Materials` nodes are numbered depth first, a parent before its children, including those inside text and button children, which is the order of `ResolvedMaterials.nodes`. `Touch` nodes are numbered the same way among themselves. The numbering lives in `MaterialsNumbering` in `Packages/Materials`, and every caller uses it.
- `materials_enabled` in Remote Config switches them at launch, for chat and Pocket alike. `TrUAPIHostRuntimeProvider.materialsEnabled` holds the value the core was built with, and faces read it there, so a refresh during a launch changes neither. With it off, `Touch` nodes take no finger and draw their children alone.
- A `Touch` node takes the finger only past two gates. The node gate is the core's per-node limit decision, carried on the `Touch` widget node. The host gate is `MaterialsFaceFactory`, which reads `materials_enabled` from `TrUAPIHostRuntimeProvider` and checks GPU availability. Both bridges answer `.rendererTouch` from that GPU check, `MaterialsFaceFactory.canDrawFaces`. The core already answers no while Materials are off.
- A card whose trees hold no `Materials` and no `Touch` node gets no face.
- A `MaterialsFace` has images, noise and Bases only while something holds its pixels through `holdPixels()`. Each node holds them while on screen, and `MaterialsRecentPixels` keeps the faces that left it last, up to 96 MB, so scrolling back to a chat card loads nothing. It keeps them only while a chat is open: `ChatInteractor` holds a session, and closing the chat frees them, as do a memory warning and the background. A card past the budget is freed too, although `ProductMessageDecoder` keeps every decoded message's face. `MaterialTextureCache` gives cards that draw the same image bytes one texture. A node whose compiled layers never read its children takes no snapshot: its Base is one clear pixel. A face nobody holds compiles its shaders ahead. `PocketCollectionCardView` holds them for its whole life, so coming back to the Pocket tab shows no Plain card first.
- A list keeps the cells it scrolled away in the window, so a node in one drops its `GPUSurface`, which would go on drawing and hold its drawables. A node that leaves the window keeps its surface: mounting a new one on return would show the node Plain for a frame.
- `MaterialsFace` keeps a `MaterialsTouchArea` per `Touch` node while its props and size stay, so the trail and fired triggers survive a new tree. `TouchNodeView` in PolkadotUI takes the finger and hands each sample to it through `WidgetTouchAreas`. `TouchNodeView` looks its area up in its body, which makes nothing. It asks the face to make the area from `onChange`, when its size changes or the lookup comes back empty. The face holds its areas as observed state, so the Materials nodes inside pick up a new area without a separate signal. VoiceOver offers one action per trigger, so two triggers that send the same action stay apart. An action plays the finger path of its trigger through the same area, so a drag fires once and is no longer offered after VoiceOver played it. A drag a finger already fired stays offered until VoiceOver plays it once, and that activation sends nothing.
- `Elapsed` counts from the first frame a renderer draws, and from the next frame again when a new tree keeps the renderer.
- The surface redraws on the renderer's `drawRevision`, which only increases and moves on a new Base and on each touch change. The renderer reads Reduce Motion from each frame the surface hands it, so turning it on with a card on screen takes effect at the next frame.
- A node with a bleed draws its layers that many points past its bounds, over a Base that leaves the margin clear. Its surface is lifted out of the tree through `widgetLiftedSurface`, and the host draws it with `widgetLiftedSurfacesOverlay()`, past the clip of every node around it. `PocketProductCardView` applies that after its rounded clip, so the bleed leaves the card. A node without a bleed draws its surface over itself.

## Seams

| Seam                          | Where                                    | When to touch                        |
|-------------------------------|------------------------------------------|--------------------------------------|
| Payment approval              | `Modules/Products/PaymentRequest/`       | Changing who sees the payment sheet |
| Funding overlay and history   | `Modules/Funding/`                       | The Add/Withdraw sheet the core's funding sessions start from, provider frames, the CASH card's funding history (read from the core with `fundingHistory()`) |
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
