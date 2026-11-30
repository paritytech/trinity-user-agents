---
task: Expanded Pocket card as its own module, with the page drawn above the native face
date: 2026-11-12
status: draft
files_touched:
  - polkadot-app/Modules/Products/Pocket/ExpandedCard/ExpandedPocketCardProtocols.swift
  - polkadot-app/Modules/Products/Pocket/ExpandedCard/ExpandedPocketCardViewFactory.swift
  - polkadot-app/Modules/Products/Pocket/ExpandedCard/ExpandedPocketCardInteractor.swift
  - polkadot-app/Modules/Products/Pocket/ExpandedCard/ExpandedPocketCardPresenter.swift
  - polkadot-app/Modules/Products/Pocket/ExpandedCard/ExpandedPocketCardWireframe.swift
  - polkadot-app/Modules/Products/Pocket/ExpandedCard/ExpandedPocketCardViewController.swift
  - polkadot-app/Modules/Products/Pocket/ExpandedCard/ExpandedPocketCardViewLayout.swift
  - polkadot-app/Modules/Products/Pocket/ExpandedCard/WidgetView.swift
  - polkadot-app/Modules/Products/Pocket/ExpandedCard/JSEngineScript+CardInset.swift
  - polkadot-app/Modules/Products/Pocket/PocketOpenedCardView.swift
  - polkadot-app/Modules/Products/Pocket/PocketCardOpening.swift
  - polkadot-app/Modules/Products/Pocket/PocketCardHosts.swift
  - polkadot-app/Modules/Products/Pocket/PocketPrewarmer.swift
  - polkadot-app/Modules/Products/Pocket/PocketPullDown.swift (isPulling, read by the card's face outcome)
  - polkadot-app/Modules/Products/Pocket/PocketCardScreenViewController.swift (deleted)
  - polkadot-app/Modules/Products/Pocket/PocketCardSurface.swift (deleted)
  - polkadot-app/Modules/SPA/SPAViewFactory.swift
  - polkadot-app/Modules/SPA/SPAProtocols.swift
  - polkadot-app/Modules/SPA/SPAViewController.swift
  - polkadot-app/Modules/SPA/SPASimplifiedViewController.swift
  - polkadot-app/Common/Navigation/ModuleNavigator.swift
  - polkadot-appTests/Products/ExpandedPocketCardInteractorTests.swift
  - polkadot-appTests/Products/ExpandedPocketCardPresenterTests.swift
  - polkadot-appTests/Products/PocketCardHostsTests.swift
  - polkadot-appTests/Products/PocketPrewarmerTests.swift
  - polkadot-appTests/Helpers/Mocks/StubSPAView.swift
  - .claude/docs/architecture/product-loading.md
seams_used:
  - SPARustRuntime (start(with:onPhase:) -> SPARuntimeStart, useLatestBuild() -> ProductContent?)
  - SPARustRuntime.ProductOpening(loader:strategy:resolver:) and pageScripts
  - RustRuntimeEnvironment.makeExpandedCardExecution(productId:routers:face:)
  - ExpandedCardFaceShowing, held weakly by RustProductExecutionBridge
  - ProductPresenceRegistering and SPAProductReloading (ProductUpdateCoordinator)
  - PocketFlightScreen, PocketFlight, PocketPullDown, PocketClosePull, PocketNavigation
  - SPAJSEngine with SPANavigationDecisionHandling
  - ProductVisibility / ProductPageShowing
must_not_touch:
  - polkadot-app/Modules/SPA/SPAJSEngine.swift
  - polkadot-app/Modules/SPA/SPARustRuntimeInteractor.swift
  - polkadot-app/Modules/SPA/SPANativeRuntimeInteractor.swift
  - polkadot-app/Modules/Products/SPA/Rust/SPARustRuntime.swift
  - polkadot-app/Modules/Products/TrUAPI/RustRuntimeEnvironment.swift
  - polkadot-app/Modules/Products/TrUAPI/RustProductExecutionBridge.swift
  - polkadot-app/Modules/Products/Pocket/PocketFlight.swift
  - Packages/Products
  - rust/, android/, docs/rfcs/ (outside hosts/ios)
out_of_scope:
  - Native SPA runtime for the card (Rust runtime only)
  - Chat entry, more button, chain status strip on the card
  - Fixed widget sizing from manifest dimensions
  - set_back_shown (card back) host support
  - Renaming SPARustRuntime
  - Unit tests for views, layouts and the web view (UI is checked on device)
  - The test product (rus-pocket-e2e) and the humanity page changes
---

## Goal

Open an expanded Pocket card in its own VIPER module instead of nesting the SPA module in
`PocketCardScreenViewController`. The native card face is drawn at the top, the product page runs
in a transparent full-screen web view above it, and the page can draw over the face (the expanded
card layering RFC, `docs/rfcs/expanded-card-layering.md`).

## Approach

Already in place on this branch:

- `ProductContentLoading.open(_:strategy:...)` with `ExecutableKindStrategy` (`.fixed`, `.withAppFallback`).
- `SPARustRuntime` opens content with the strategy it is created with, returns
  `SPARuntimeStart { url, resolution: RuntimeProductResolution }`, reloads with
  `useLatestBuild() -> ProductContent?` on the served kind, and injects `pageScripts` after its own.
- `RustRuntimeEnvironment.makeExpandedCardExecution(face:)` opens a Widget execution even for an
  app archive; the bridge holds the face weakly and answers `.notPresented` once it is gone.
- `WidgetView` (transparent full-screen web view, `onScroll`, loading and failure overlay below the
  inset, retry) and `JSEngineScript.pocketCardInset(_:)`.

The module reuses `SPARustRuntime` with a different execution, strategy and page scripts. The page
is the only scroll view; the face follows its offset. `setFaceShown(false)` means the page covers
the face: the face stays drawn and touches over it go to the page. Nothing moves or resizes.
Swipe down to close is the existing `PocketPullDown`, installed by the new screen.

## Steps

### 1. Scaffold (T8)
- Run `./generate-viper-module.sh ExpandedPocketCard`, then move the generated files into
  `Modules/Products/Pocket/ExpandedCard/`. The layout uses app types (`WidgetView`,
  `SPALoadIndicator`), so `ExpandedPocketCardViewLayout.swift` moves from PolkadotUI into the app
  folder; delete the generated view model if nothing uses it.
- `ExpandedPocketCardViewFactory.createView(card:page:contentSource:flowState:)` returns nil when
  the runtime provider or shared runtime is missing, as `SPAViewFactory.createRustView` does.
- Extract the `RustRuntimeEnvironment` construction from `SPAViewFactory.createRustView` into one
  shared static helper both factories call, rather than copying it.
- The factory creates the runtime per start: `makeExpandedCardExecution(productId:routers:face:)`
  with the interactor as face, `ProductOpening(loader:strategy: .withAppFallback(.widget), resolver:)`,
  `pageScripts: [.pocketCardInset(inset)]`. The inset is the screen's top safe area (navigation bar
  included) plus `PocketOpenedCardView.height`, measured by the view controller in
  `viewIsAppearing` and passed down through `setup(engine:cardInset:)`.

### 2. Interactor (T9)
- Creates the runtime, starts it with the engine and a phase handler, hands `start.url` to the
  presenter, keeps `start.resolution.content` as the served content.
- Registers presence with `served.contentId`, `resolution.product?.displayName`; unregisters in
  deinit. Conforms to `SPAProductReloading`: `servedContentHash`, `serveAppliedBuild()` through
  `useLatestBuild()`, re-registering when the returned content id differs.
- `checkForNewBuild()` on appear calls `requestRefresh(of:)`.
- Conforms to `ExpandedCardFaceShowing`; forwards to the presenter, which asks the view.
- Retry disposes the runtime and starts a fresh one; deinit disposes.
- No chat, no chain status, no more actions.

### 3. Presenter, view controller, layout (T10)
- Layout: face host (`PocketOpenedCardView` in a hosting controller) at the top under the safe area,
  `WidgetView` over the whole screen above it.
- The face follows `WidgetView.onScroll` (`transform` by `-offset`).
- Hit test: while the face is not covered, a point inside the face's current frame goes to the face
  host; everything else to the web view. While covered, the web view gets every touch.
- Face outcomes in the view: `.notPresented` when not in a navigation stack or popping,
  `.userMoving` while `PocketPullDown` is active, pending until `endFlight` while in flight
  (as `pendingFaceShown` does today), otherwise `.applied`. `applyOpeningFace(shown:)` sets the
  starting covered state.
- The view controller creates the `SPAJSEngine` on `widgetView.webView` with the dotNS or
  direct URL navigation handler, and forwards intercepted navigation and deeplinks to the presenter.
- Conforms to `PocketFlightScreen` (flight API taken over from `PocketCardScreenViewController`),
  `NavigationTransitionAnimating`, `TabBarRootStandIn`, `ProductPageShowing`; system swipes off and
  the left-edge back swipe as today.
- Move `PocketOpenedCardView` out of `PocketCardScreenViewController.swift` into its own file.
- Wireframe: `openDeeplink`, close.

### 4. Swipe down to close (T16)
- Install `PocketPullDown(screen: self, close:)` in the new screen; it already gives the AssetDetails
  drag, blur, fade, threshold and spring. No new gesture code.

### 5. Pocket switch (T12)
- `PocketCardOpening` builds the card module through `ExpandedPocketCardViewFactory` and pushes its
  view controller directly; reopening at a new `pageQuery` calls `navigate(to:)` on the module view.
- `PocketCardHosts.CardProduct` holds the module view; `surface` is dropped and `isOnDisplay` comes
  from the view controller.
- `PocketPrewarmer` warms `.withAppFallback(.widget)`.
- `ModuleNavigator` checks for the new view controller type.

### 6. Cleanup (T15)
- Delete `PocketCardScreenViewController.swift` and `PocketCardSurface.swift`.
- Remove `SPAViewProtocol.pageScrollView` and its implementations, if nothing else reads it.
- Update `PocketCardHostsTests`, `PocketPrewarmerTests`, `StubSPAView` and the product loading doc.

## North-Star Alignment

One scroll owner per screen and a VIPER module per screen. The SPA module loses its card-only
surface (`pageScrollView`), and the Rust runtime is shared rather than duplicated.

## Risks

- The page must leave the face area clear and call `setFaceShown(false)` before drawing over it.
  Pages built for the old layout hide the face; humanity must ship the inset first.
- KVO-driven face can trail a fast fling by a frame; if visible on device, put the face inside the
  web view's scroll view content instead.
- The inset must be correct before first paint; it is fixed at module creation from the window.

## Verification

- [ ] Interactor tests: start serves the resolution, registers and unregisters presence, reloads
      the applied build and re-registers on a content id change, retry recreates the runtime,
      face requests reach the presenter.
- [ ] Presenter tests: load phases and failures reach the view, face requests return the view's outcome.
- [ ] `PocketCardHostsTests` and `PocketPrewarmerTests` updated and passing.
- [ ] Device check on rus-pocket-e2e (widget and app-only domains) and humanity: face follows the
      scroll, overlays cover the face, touches route by covered state, pull down closes, flight works.
- [ ] Build succeeds (`TRUAPI_USE_LOCAL_BINARY=1`, scheme `polkadot-app`).
- [ ] Tests pass; swiftlint clean on touched files.
