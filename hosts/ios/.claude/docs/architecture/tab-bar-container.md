# Tab Bar Container

The bottom tab bar is SwiftUI inside a thin UIKit shell. SwiftUI draws the bar row, the center control, the center panel and the shelf. UIKit keeps the three jobs that need a `UIViewControllerTransitionCoordinator` or a `UIView` hit test: the fold, the passthrough hit testing, and the Clearance that content is inset by.

`MainTabBarViewController` is a plain `UIViewController`. It mounts one child at a time, owns the Top bar, and writes the bottom insets on the tab and content controllers.

## Model in brief

- The bar row has four fixed slots around a center hole. Slots select tabs or open the shelf.
- The center control sits in the hole and morphs into the center panel. Every size is read from one progress value between 0 and 1.
- One value, `TabBarPanelKind?`, says which panel is open: `.shelf` or `.content(.scan)`. The shelf and the center panel cannot both be open.
- One value, `TabBarVisibilityState` (`shown`, `tucked`, `hidden`), says where the bar sits. The fold controller animates it.

## Ownership

```
MainTabBarViewController            container, Top bar, widget and inset layout, SPAHosting
├── TabBarContainer                 mounts one tab or one SPA
├── TopBarView                      scroll edge effect behind the status bar
│   └── TopBarControlsView          Status button as the trailing accessory
│       └── TopBarContentView       Back, name pill and buttons of one item
└── TabBarBottomChromeController    bar, panels, fold, outside tap, bar items
    ├── dimHost                     UIHostingController<TabBarDimView>, full-screen scrim below the surface
    ├── TabBarFoldController        visibility state, auto-hide, hide progress via DockletMotion,
    │                               CADisplayLink; sole writer of the surface transform
    └── TabBarChromePassthroughView full-bleed, hit tests only the outside-tap area while a panel is open, and the Grab zone while a tip is up
        ├── TabBarChromeSurfaceView fold transform target, bar layout
        │   └── TabBarBarHostView   accepts touches in the bar row and the open panel's rise
        │       └── UIHostingController<TabBarBarView>
        │                           SwiftUI bar row, center control, shelf; reads TabBarBarViewModel
        └── Edge glow view          TabBarEdgeGlowView, right-edge glow of a tucked bar, outside the surface transform
```

## Where Things Live

| Thing | Location |
|---|---|
| Container controller | `polkadot-app/Modules/MainTabBar/MainTabBarViewController.swift` |
| Widget and inset layout | `polkadot-app/Modules/MainTabBar/MainTabBarViewController+Widgets.swift` |
| SPA hosting | `polkadot-app/Modules/MainTabBar/MainTabBarViewController+SPA.swift` |
| Child mounting | `polkadot-app/Modules/MainTabBar/Container/TabBarContainer.swift` |
| Tab-vs-SPA selection | `polkadot-app/Modules/MainTabBar/Container/TabBarContentSelection.swift` |
| `hidesBottomBarWhenPushed` resolution | `polkadot-app/Modules/MainTabBar/Container/TabBarHiddenPolicy.swift` |
| Re-tap behaviour | `polkadot-app/Modules/MainTabBar/Container/TabBarReselectionPolicy.swift` |
| Main scroll view search (scroll-to-top, bottom pin) | `polkadot-app/Modules/MainTabBar/MainTabBarViewController.swift` (`UIView.mainScrollView`) |
| Bottom chrome: bar, panels, fold, clearance | `polkadot-app/Modules/MainTabBar/Chrome/TabBarBottomChromeController.swift` |
| Chrome apply input | `polkadot-app/Modules/MainTabBar/Chrome/TabBarChromeContext.swift` |
| Passthrough hit testing | `polkadot-app/Modules/MainTabBar/Chrome/TabBarChromePassthroughView.swift` |
| Edge glow band, boost and shimmer | `polkadot-app/Modules/MainTabBar/Chrome/TabBarEdgeGlowView.swift` |
| Fold transform target, bar width | `polkadot-app/Modules/MainTabBar/Chrome/TabBarChromeSurfaceView.swift` |
| Fold state machine | `polkadot-app/Modules/MainTabBar/Chrome/TabBarFoldController.swift` |
| Fold state resolution | `polkadot-app/Modules/MainTabBar/Chrome/TabBarVisibilityState.swift` |
| Docklet motion core: hide progress, settle (spring or Reduce Motion fade), release velocity, content fade target | `polkadot-app/Modules/MainTabBar/Chrome/DockletMotion.swift`, `DockletSpring.swift`, `DockletReducedFade.swift`, `DockletDragSamples.swift` (pure value types) |
| Path: pose, hold, aim, direction lock, Edge glow and Grab zone rects | `polkadot-app/Modules/MainTabBar/Chrome/DockletPath.swift`, `DockletDrawbridge*.swift`, `DockletHeldPose.swift`, `DockletAim.swift`, `DockletDirectionLock.swift`, `DockletGeometry.swift` (pure value types) |
| Auto-hide and session peek | `polkadot-app/Modules/MainTabBar/Chrome/DockletAutoHide.swift`, `DockletTouchObserver.swift`, `DockletPeek.swift` |
| Edge glow profile | `polkadot-app/Modules/MainTabBar/Chrome/DockletGlowProfile.swift` (pure value type) |
| Fold controller outputs and helpers | `polkadot-app/Modules/MainTabBar/Chrome/TabBarFoldController+Outputs.swift`, `Task+Delayed.swift`, `CGFloat+Easing.swift` |
| Panel state machine | `polkadot-app/Modules/MainTabBar/Chrome/TabBarPanelController.swift` |
| Panel kinds | `polkadot-app/Modules/MainTabBar/Chrome/TabBarPanelKind.swift` |
| Bar row view (SwiftUI) | `polkadot-app/Modules/MainTabBar/Chrome/TabBarBarView.swift` |
| Bar row state | `polkadot-app/Modules/MainTabBar/Chrome/TabBarBarViewModel.swift` |
| Shelf content (SwiftUI) | `polkadot-app/Modules/MainTabBar/Chrome/TabBarShelfView.swift` |
| Slots | `polkadot-app/Modules/MainTabBar/TabBarSlot.swift`, slot list in `MainTabBarPresenter.swift` |
| Slot-to-tab index mapping | `polkadot-app/Modules/MainTabBar/Chrome/TabBarSlotMap.swift` |
| Tab items | `TabBarItem` in `polkadot-app/Modules/MainTabBar/MainTabBarProtocols.swift` |
| Center panel height declaration | `polkadot-app/Modules/MainTabBar/Chrome/TabBarCenterContentHeight.swift` (`.fits(CGFloat)` or `.fill`) |
| Center panel content (scanner) | `polkadot-app/Modules/MainTabBar/ScanPanelViewController.swift` |
| Tip presenter: one popover at a time, Docklet tuck parameters, outside-tap dismissal | `polkadot-app/Modules/MainTabBar/Chrome/TabBarTipController.swift` |
| Tip types, rules, parameters, step list | `polkadot-app/Modules/MainTabBar/Tips/TabBarTipDefinitions.swift`, `TabBarTips.swift` |
| Tip step (anchor, `onShow`), anchors, popover body | `polkadot-app/Modules/MainTabBar/Tips/TabBarTipStep.swift`, `TabBarTipAnchor.swift`, `TabBarTipViewStyle.swift` |
| First eligible tip step | `polkadot-app/Modules/MainTabBar/Tips/TabBarTipOrderedSequence.swift`, `TabBarTipSequenceProtocol.swift` |
| Floating widgets | `polkadot-app/Modules/MainTabBar/TabBarWidgetController.swift`, `MainTabBarFloatingWidgetStackView.swift` |
| Hosted SwiftUI screen safe area (moves with Clearance) | `Packages/PolkadotUI/Sources/Helpers/SafeAreaFollowingHostingController.swift` |
| Bar, center control, shelf container | `Packages/PolkadotUI/Sources/Components/DSTabBarShell/DSTabBarContainer.swift`, `DSTabBarCenterControl.swift` |
| Centre glyph, grabber, rim | `Packages/PolkadotUI/Sources/Components/DSTabBarShell/DSTabBarCenterGlyph.swift` |
| Content fade (icons and labels opacity, read by leaf views) | `Packages/PolkadotUI/Sources/Components/DSTabBarShell/DSTabBarContentFade.swift` |
| Drag input for centre panel content (`centerPanelDrag`) | `Packages/PolkadotUI/Sources/Components/DSTabBarShell/DSTabBarCenterDrag.swift` |
| Selection pill (`dsTabBarSelectionPill`) | `Packages/PolkadotUI/Sources/Components/DSTabBarShell/DSTabBarSelectionPill.swift` |
| Full-screen dim scrim host | `polkadot-app/Modules/MainTabBar/Chrome/TabBarDimView.swift` |
| Bar outline, morph shape, geometry | `Packages/PolkadotUI/Sources/Components/DSTabBarShell/DSTabBarShape.swift`, `DSTabBarMorphShape.swift`, `DSTabBarStyle.swift` |
| Bar material, dim layer | `Packages/PolkadotUI/Sources/Components/DSTabBarShell/DSTabBarMaterial.swift`, `DSTabBarVariableBlur.swift` |
| Colours and type | `DSTabBarStyle.Palette` (token-less values only) in `DSTabBarStyle+Palette.swift` and `DSTabBarStyle.swift`. Themed colours and type come from DesignSystem tokens |
| Bar item and chip models | `polkadot-app/Modules/MainTabBar/Chrome/TabBarBarItem.swift` (`TabBarBarItem`), `TabBarShelfChip.swift` (`TabBarShelfChip`) |
| Bar icons | `Packages/PolkadotUI/Sources/Components/DSTabBarShell/DSTabBarConnectionGlyph.swift`, `DSTabBarTabsGlyphView.swift` |
| Top bar in the container: content, visibility | `polkadot-app/Modules/MainTabBar/MainTabBarViewController+TopBar.swift` |
| Top bar: view, item, content, name pill, round button, control, glass | `Packages/PolkadotUI/Sources/Modules/TopBar/` |
| Status button and its indicator | `TopBarStatusButton.swift`, `NetworksIndicatorView.swift` in `Packages/PolkadotUI/Sources/Modules/TopBar/` |
| Top bar scroll edge effect and page colour | `TopBarView.swift`, `TopBarPageSampler.swift`, `TopBarThemeWashView.swift` in `Packages/PolkadotUI/Sources/Modules/TopBar/` |
| Networks popover, shared with the Presented product | `NetworksPopoverPresentable.swift`, `NetworksPopoverViewFactory.swift` in `polkadot-app/Modules/MainTabBar/`, `NetworksPopoverView.swift` in `Packages/PolkadotUI/Sources/Modules/TopBar/` |
| Top bar content of an open chat | `topBarItem` in `polkadot-app/Modules/Chat/ChatViewController.swift` |
| Top bar content of a product | `polkadot-app/Modules/MainTabBar/TopBarItemProviding.swift`, `makeTopBarItem(title:)` in `polkadot-app/Modules/SPA/SPAMenuElements.swift` |
| Top bar of a full-screen Presented product | `polkadot-app/Modules/SPA/SPASimplifiedViewLayout.swift` |
| SPA tab store and controller pool | `polkadot-app/Modules/Browser/SPABrowserCoordinator.swift`, `polkadot-app/Modules/Browser/Pool/SPAControllerPool.swift` |
| SPA chip view models | `polkadot-app/Modules/MainTabBar/SPATabChipViewModel.swift` |
| `topmostViewController` | `Packages/UIKitExt/Sources/UIWindow/UIWindow+keyWindow.swift` |
| `mainTabBarController` | `polkadot-app/Common/Extension/UIApplication+MainContainer.swift` |

## Bar Row

`DSTabBarContainer` lays out two slots left of the center hole and two right of it. The bar row takes four `TabBarSlot` values, in the order the presenter lists them. A build with Browse lists chat, wallet, browse and the Apps slot (`.action(.spaTabs)`). A build without Browse lists chat, wallet, settings and the Network slot (`.action(.connectionStatus)`). `FEATURE_PRODUCTS` picks the list. Each slot is a `TabBarSlotView(index:model:)`, and each shelf cell takes its chip and the model. They call `TabBarBarViewModel` handlers at tap time, so no closures are passed to them.



The bar row is an accessibility container with the tab-bar trait.

**Center hole.** The notch is cut from the bar's top edge. Its bowl is sized from the center button, so the resting center button stands above the bar. The two inner slots stop at the shoulders of the bowl. `DSTabBarShape` cuts the same bowl from the bar. While the shelf is open, the part of the bowl above the row is cut as well, so the resting button keeps its ring.

**Outline and notch.** `DSTabBarShape` is the outline, the border and the clip that cuts the notch. On iOS 26 and later the glass is a plain rounded rect and the clip cuts the notch, because Liquid Glass puts a notch in the wrong place while the Docklet is rotated.

**Selection pill.** `DSTabBarContainer` draws the pill behind the slot at its `selectedSlot`. The pill slides between slots, and snaps under Reduce Motion. `TabBarBarViewModel.selectedSlot` takes that slot from `TabBarSelectionPlacement`:

- A tab: that tab's slot.
- A mounted product with the shelf closed: the Apps slot.
- A mounted product with the shelf open: no bar slot. The pill draws behind that product's cell in the shelf (`dsTabBarSelectionPill(isSelected:)`), so it is drawn once.
- A build without Browse: the current content tab. A Presented product is never mounted, so the pill never moves to the Network slot.

- A tab slot selects a tab. Taps are plain taps. There is no drag across tabs.
- The Apps slot opens the shelf (with Browse). It shows the open-product count and reads as active while the shelf is open or a product is mounted.
- Without Browse, the Network slot opens the Shelf instead. It holds chain status rows, not products.
- `TabBarSlotMap` converts between bar position (item index) and tab position (tab index). Only tab indices cross into `TabBarContainer`.
- Titles appear under the icons only when the interactor enables labels (`setLabels(visible:)`).
- While the bar is tucked, no slot is reachable. A drag from the grab zone restores the bar. Opening the Scan panel from a screen also restores it (`openPanelShowingDocklet`, used by "add contact" in Contacts), because the panel lives in the Docklet. A tap on the Edge glow, a Slot or a tip never restores it.

## Center Control and Center Panel

The center control, `DSTabBarCenterControl`, sits in the hole and shows the center button at rest. It draws the center panel when open. It is built from these parts:

- **Morph shape** (`DSTabBarMorphShape`). One outline for the resting button and the open panel. Its body rounds into a lobe under the bottom edge. Below the card width the outline eases toward a circle, so the resting button is a circle.
- **Glyph** (`DSTabBarCenterGlyph`, in `DSTabBarCenterGlyph.swift`). The viewfinder brackets (`DSTabBarScanFrameShape`) sit in the lobe in both states. The glyph shrinks and drops as the panel opens. It applies the content fade itself (see Fold).
- **Materials** (`DSTabBarBarMaterial`, `DSTabBarCenterMaterial`). Both draw `DSDockletGlass`, the glass shared by everything that has to match the Docklet: the bar in its notch-less rounded rect, the control in the morph shape. On iOS 26 and later it is frost under clear Liquid Glass, filled with `bgSurfaceMain` at 65%. It does not clip itself, so the caller does. Earlier systems use the variable blur, where the control has its own material. The bar and the control are separate surfaces, so each tunes its own intensity. Dark themes add the grey wash and the open fill. Light themes (read from `colorScheme`, which the app sets from the theme) use a stronger blur with neither.
- **Rim** (`DSTabBarCenterRim`). A hairline along the morph shape's edge.
- **Dim layer** (`DSTabBarDimLayer`, hosted by `TabBarDimView`). Dims the whole screen behind an opening center panel. It follows `centerProgress`.
- **Grabber** (`DSTabBarCenterGrabber`). A handle on the open panel. It shows with the content.

Every width, height and radius is read from one progress value. The shape is valid at any point of a drag.

**Gradient rule.** Gradient strokes on a resizing shape must be wrapped in a drawing group. SwiftUI rasterises gradient strokes on the CPU, so an unwrapped stroke costs a full frame on every morph step.

**States.** The center panel has two states, and both use the same panel:

- **Scan state.** The camera is live. The center button opens it on a tap.
- **Search state.** The search field has focus. The panel fills the room above the bar. The bar row fades out while the panel stays.

Scan and Search change the layout with the same open motion. A Scan ↔ Search change while open does not close the panel.

**Gestures.** A tap opens the Scan state. An upward swipe on the button opens the panel into the Search state. A downward drag or a tap closes it. A flick decides the end of a drag. Without a flick, the halfway point decides. Content drags from the open panel never open the Search state. The panel's content reads `centerPanelDrag` (`DSTabBarCenterDrag`, an `@Entry` environment key) and passes its pan through it, so the same settle applies.

**Settling.** The control reports open or closed to the chrome (`onSettled`) when its own settle completes. It never reports during a drag. A UIKit-driven move through `TabBarBarViewModel.setCenterPanelOpen` reports at the end of its animation. A drag past open stretches the panel. A drag past closed clamps at closed. Both commit only on release and settle. A cancelled drag settles to the nearer end. A grab during a settle starts from the on-screen progress.

**Content visibility.** During a drag, the content (the scanner) and the grabber appear only after the drag covers most of the travel. A settle open shows them at once. They ride the panel's top edge while the shape crops them. On a close, the shape moves first. The content and the grabber fade out with the close's final part. The Search state's results list fades in after a state change. Under Reduce Motion, the progress snaps and the content cross-fades. A close waits for that cross-fade before the shape snaps.

**Content lifetime.** The chrome builds the content the first time the control shows it. The control removes the content when it removes the panel.

**Panel height.** The panel declares its height rather than measuring the content. `ScanPanelViewController.declaredContentHeight()` returns a `TabBarCenterContentHeight`:

- `.fits(CGFloat)` for a fixed height. `ScanPanelViewLayout.declaredHeight` owns the layout constants.
- `.fill` while search has focus. The chrome caps the panel at `availablePanelHeight`, the room between the bar row and the chrome's top safe area, which ends 8 pt below the Top bar.

The chrome takes the width from `DSTabBarStyle.rowWidth(inAvailableWidth:)` of its own view width, not from the hosting view. The hosting view is laid out after the chrome. The chrome recomputes the height on layout and whenever the content reports a change. Measuring a live camera would start a second capture session, so the height is never measured from it.

**Search focus.** The scan panel's search field is always present. Focusing it puts the panel in the Search state. `ScanPanelViewController.onSearchFocusChanged` reports focus. `MainTabBarViewController` passes it to `TabBarBottomChromeController.setBarHidden(_:)`. `DSTabBarContainer`'s `isBarHidden` fades the bar row out while the panel stays. The bar returns when focus ends. Closing or folding the panel also ends focus. A pan that begins on the search field stays with the field and does not move the panel.

**Swipe into Search.** This flow opens the Search state from a swipe on the center button.

1. `DSTabBarCenterControl` takes two optional swipe callbacks. `onSwipeOpenBegan` fires once per drag. It fires when a drag on the button that began short of fully open moves up past the tap slop. Content drags from the open panel never fire it. The package does not know what the callback means.
2. `TabBarBottomChromeController` forwards both callbacks to `TabBarBarViewModel`. A nil `onCenterPanelSwipeOpenBegan` keeps a swipe opening like a tap. `onSwipeOpenLanding` is always set.
3. `MainTabBarViewController` holds `isSearchSwipePending`. The scan panel controller may not exist yet when the swipe begins. The panel declares `.fill`, so the travel runs to the filled panel's top.
4. `ScanPanelViewController.setSearchPending(_:)` shows the Search state layout without focus and keeps the camera off. The bar keeps the Scan state look.
5. `onSwipeOpenLanding` fires when the release settles open, partway through the settle. It fires at once under Reduce Motion. The chrome commits `.content(.scan)` first. `currentKeyboardLift` then sees the open scan panel when the keyboard frame changes. The host then calls `focusSearch()`, which runs the normal focus path.
6. `setCenterPanelOpen(true)` returns early because the progress is already open. The release animation is not restarted.
7. A close or a settle to closed drops the swipe and calls `setSearchPending(false)`. The panel returns to the Scan state's layout. The chrome reuses the content controller until a committed close. A swipe that never landed open never commits one.

**Keyboard.** The lift lives in `barModel.keyboardLift` and moves with the panel in one transaction.

**Search field and list.** The scan panel's field (`DSSearchRowView`), and its scan button share the field material, `DSTabBarFieldMaterialView`. The field switches its icon position between the Scan state and the Search state (`setSearchFocused`). The results list is shared with the full-screen Search Contact screen. Colours are DesignSystem theme tokens that follow all five themes. `DSTabBarFieldMaterialView` and `DSSearchRowView` re-apply their resolved colours when `DSThemeTrait` changes. `DSTabBarStyle.Palette` keeps only the values with no plain token: the glass stroke, the selection fill, the grabber, the glass wash, the open fill and the dim wash. Search type uses DS typography tokens, so the bar has no type style of its own. `DSAsyncAvatar` loads the contact's image over its placeholder at `.s40`.

## Closing and Capture

**Prepare before close.** Before the close animation starts, the chrome calls `ScanPanelViewController.prepareForClose()`. It stops capture, then cancels the search. Ending search focus therefore does not restart the camera.

- `closeCenterPanel` calls it before it moves the progress. The control removes content a drag already hid as soon as the progress reaches 0. That removal ends search focus.
- `applyCommittedPanel` calls it again. The second call does nothing.
- The control never removes content mid-drag. A drag held at closed leaves the removal to its settle, after `onSettled`.
- While search has focus, `setCaptureActive(true)` from a settle that re-reports open leaves the camera off.

**Preview attach.** Attaching or detaching `AVCaptureVideoPreviewLayer.session` on a running session reconfigures it on the main thread. This is slow enough to show as a stall. The rules that follow from it:

- Pausing capture (search focus, close) only hides the preview and stops the session. The layer stays attached, so a restart does not reconfigure.
- `EmbeddedQRScannerViewController` detaches the layer once, when its view disappears. It detaches at once on a stopped session. Otherwise it waits for `AVCaptureSession.didStopRunningNotification`. A restart cancels that wait.
- `QRCaptureService` calls `stopRunning` only on a running session. Queued extra stops from the presenter's and the service's `deinit` could land inside the detach, which throws.
- The first attach happens before the session starts. `QRCaptureService` calls `qrCapture(service:willStart:)` through `DispatchQueue.main.sync` before `startRunning`. The view attaches the stopped session and does not show it. After the start, `configureVideoLayer` finds the layer attached and only fades the preview in.
- Nothing on the main thread may wait synchronously on the capture queue. A `main.sync` that waits on that queue deadlocks.

**Opening from code.** `ModuleNavigator.openScanPanel()` sets `.content(.scan)`, and the control follows through `setCenterPanelOpen`. Closing the panel from any source closes the control.

**Reduce Motion.** The geometry snaps, and only the content cross-fades.

## Haptics and Accessibility

**Haptics.** Each component plays feedback next to the gesture that triggers it: the center control on open and close, a slot on every tap. The chrome plays a heavy impact on a user tuck, a medium impact on a user restore, and selection ticks while a drag moves the bar. Auto-hide plays no haptic.

**Accessibility.** The center control is a button whose label changes while the panel is open, and the escape action closes the panel. All labels are `LocalizedStringResource`.

**Tucked bar and VoiceOver.** While the bar is tucked, the Edge glow is its only accessibility element, and activating it restores the bar. Focus moves to the glow on tuck and back to the bar on restore. Auto-hide never runs while VoiceOver is on.

**Reduce Motion.** Read live, and observed for changes. Moves that are not a drag fade (`DockletReducedFade`). A drag still follows the finger. Only the icons, labels and center glyph fade, and the Edge glow follows that fade. Turning Reduce Motion on during a settle ends that settle at its destination. The first-hide peek does not play. A move between `shown` and `hidden` is written without animation.

## Shelf

The Apps slot (with Browse) or the Network slot (without Browse) opens the shelf, which grows upward from the bar row. Its height is the content height, capped at the space between the bar row and the top safe area. Beyond the cap the grid scrolls.

- The top row holds a connection status icon and a settings icon. Neither is a tab. Connection status opens as a page sheet. Settings opens as a modal navigation stack. Both close the shelf first. `MainTabBarWireframe` builds that stack through the injected `TabFactoryProtocol`. Opening device details while the Settings stack is the topmost presented controller pushes onto it.
- The grid holds one cell per open product. Tapping a cell mounts that product and closes the shelf. A long press opens a context menu with Close. The cell's Close accessibility action does the same.

Without Browse, the shelf holds only the chain status rows. `setChainStatus` feeds them from `MainTabBarViewController.showChainStatus`, and `ConnectionStatusPanelView(rows:)` draws them. It has no settings icon, no product cells and no grid. The Network slot toggles it, and it does not open the connection status sheet.

## Panels

`TabBarPanelKind` is `.shelf` or `.content(TabBarAction)`. Because the shelf and the center panel are one value, opening one closes the other.

`TabBarPanelController` runs the transition. Tapping a different action closes the open panel, then opens the new one when the close completes. Tapping the open panel's own action closes it.

The open panel closes on:

- a tap outside the open panel (`isOutsideTapEnabled` on the passthrough view),
- a tab selection,
- a connection status or settings tap,
- a product tap,
- any fold state other than `shown`.

## Hit Testing and Bar Rise

UIKit stops hit testing at a view's bounds. `TabBarBarHostView` is sized to the full room above the bar at rest, which holds any open panel. It never resizes for a panel. Its `liveHeight` sets the region that accepts touches. That region is the bar row plus a rise. The row stays at the bottom.

The rise is the taller of two values:

- the resting rise, which keeps the resting center button touchable,
- the open panel's rise. For the center panel this is the panel's declared rise. For the shelf it is the shelf's content height, capped at the available height.

The rise is set when the panel state commits and is not animated. The live region is set as soon as the bar is installed. The SwiftUI springs animate what is drawn inside it.

The Grab zone is a 10 pt strip on the Path's edge, as tall as the Edge glow and narrower than it. It is only a rect, and no view claims it in hit testing, with one exception: while a tip is up, the chrome root claims it, so a drag from it passes the tip's popover (`tipGrabZone`). `TabBarChromePassthroughView` claims only the outside-tap area, and only while a panel is open. Every other touch goes to the content behind the chrome. Without a tip up, that includes touches in the Grab zone: a tap or a long press there reaches the content, and the bar stays tucked. With a tip up, a tap there does nothing and the tip stays up.

The fold pan recognizer starts on any part of the bar row, the center button and the center hole included, for a drag that the Path accepts as sideways. It does not start while the bar is `hidden` or a panel is open. It refuses touches in the Grab zone.

The grab pan (`grabPanRecognizer`, owned by `TabBarBottomChromeController`) sits on the tab container's view, which is the chrome view's superview and an ancestor of the tab content. The chrome attaches it in its layout pass. It accepts only touches that begin in the Grab zone, in any direction, and it cancels the content's touch when it begins. UIKit cannot re-deliver a touch. The content therefore gets the touch first, and the grab pan takes it over once the finger moves. Inside the Grab zone, list scrolling, a Product's web view scrolling and the system back swipe wait for the grab pan to fail. Screen-edge pans are left out of that rule, because the Wallet stack's left-edge back swipe already makes every other pan wait for it. A modally presented screen is outside the tab container's view, so a drag at its right edge does not move the bar. The two pans never share a touch. A Product's web view feeds touches to its page through recognizers that are not pans, so the wait rule does not stop them. When the grab pan begins, the chrome therefore cancels every gesture recognizer on the views under the drag's start point. The page then gets a touch start, a few touch moves and a touch cancel, and does not scroll while the Docklet is dragged.

## Fold

The Docklet's motion has a shared core and a Path. `DockletMotion` is the core. It owns the hide progress, the settle, the drag samples, the release rules, the selection ticks, the haptics, the rubber band and the content fade target. `DockletPath` is an enum that holds the route. Its one case is the Drawbridge, and that case's state (`DockletDrawbridgeState`) holds the grip and the release residual. The core reads Path-specific behavior only through `DockletPath`'s members. Each Path keeps its measurements in its own type, such as `DockletDrawbridge`.

The three states are `shown`, `tucked` and `hidden`. The bar's position between shown and tucked is one value, the hide progress: 0 when shown, 1 when tucked. `DockletMotion` (`polkadot-app/Modules/MainTabBar/Chrome/DockletMotion.swift`) owns that value. It is a pure value type with no UIKit and no clock, so the caller passes in time.

- **Shown.** The bar sits at the bottom of the screen.
- **Tucked.** On the Drawbridge, the bar turns a quarter and slides out to the right, and the Edge glow stays on the right edge (`DockletDrawbridge`).
- **Hidden.** The bar slides fully off the leading edge. There is no Edge glow and no grab zone, so tab navigation is not available on that screen. No type conforms to `TabBarChromeVisibilityCustomizing` yet, so no screen sets Hidden.

`TabBarVisibilityState.init(derived:override:)` resolves the state in this order:

1. A derived `hidden` (chat) wins over everything.
2. A user override (`tucked` or `shown`) wins.
3. Otherwise the derived state applies.

A tab root follows the same order and can be tucked by a user override. Its Clearance follows the state, so a tucked tab root takes none, and the floating widgets above it move down with the Docklet.

The derived state comes from `TabBarHiddenPolicy.deriveFoldState(in:showing:)`. It is `hidden` when the target opts out. It is `tucked` when any controller above the root, up to the target, sets `hidesBottomBarWhenPushed`. The root is excluded, so a tab root that sets the flag does not tuck. A mounted product also derives `tucked`. The grab zone can bring the bar back over it.

A pushed screen without the flag derives no state, so the Docklet stays Shown on it and the screen takes Clearance. `ExpandedPocketCardViewController` is one such screen: `PocketNavigation` pushes it onto the Wallet's stack without setting the flag.

`TabBarFoldController` holds one user override, not one per screen: `none`, `shown` or `tucked`. A user tuck or restore sets it, and so does an auto-hide tuck. The value lives in memory, so a relaunch starts with the bar shown. The fold controller ignores override requests while the bar is `hidden`.

**Navigation.** When the screen changes (push, back, tab switch, or an interactive transition resolving), the new screen starts with `tucked` if the bar was tucked. Otherwise it starts with no override, so its derived state decides. A tucked bar therefore stays tucked across navigation, including when the user leaves a product. Leaving a chat shows the bar. A mounted product or a `hidesBottomBarWhenPushed` screen still tucks.

**Tucked and hidden.** Moving between `tucked` and `hidden` writes the end pose without animation, because the bar is off screen at both ends.

**Navigation transitions.** Every animated push or pop with a transition coordinator moves the fold on the push curve, interactive or not. The host sets the incoming screen's state inside the coordinator's alongside animation, and the navigation controller's did-show callback commits it through `applyChrome(_:)`. A cancelled interactive pop applies the staying screen's rebuilt chrome in the interaction-changed callback. A transition without a coordinator, or an unanimated one, calls `applyChrome(_:)` directly. Tab switches, drags, taps and Auto-hide keep the display-link spring. See [ADR 0001](../../../docs/adr/0001-docklet-motion-display-link.md#navigation-transitions).

**Drag.** A horizontal pan that starts on the bar follows the finger live. The Path decides which pans it accepts (`acceptsPan`). A touch catches a moving bar where it is. A release that changes the rest records the user override.

**Held pose.** While a finger holds the bar, `DockletHold` (`DockletHeldPose.swift`) sets the pose.

**Release.** `DockletMotion` applies these rules to every Path. Velocity comes from the recent samples, and a final pause is ignored. The bar tucks when projected progress is at least 0.5. A drag that came back more than 30% of its furthest travel returns to the rest it started from, but only if the drag peaked above 0.05 progress.

**Bringing it back.** A drag from the Grab zone catches a tucked bar and aims it at the finger (`DockletAim`). Release uses the tuck rules, plus a fast flick inward from the Path's edge, which restores the bar however short the drag.

**Animation.** A release starts a spring (`DockletSpring`) with the release velocity, driven by a `CADisplayLink`. `TabBarFoldController` is the only writer of the chrome surface transform.

**Auto-hide.** Off until the user turns on Auto-hide docklet in Settings. With auto-hide on, a shown bar tucks itself without a drag, in two cases:

- Any touch that begins outside the Docklet tucks it at once: a tap, the start of a scroll or swipe, or a long press. The touch still reaches the screen beneath it.
- Otherwise it tucks 3 s after the last touch or hardware key press.

The Docklet is the bar and the open panel. A touch in the Grab zone is not a touch on the Docklet. A touch counts as the bar only when it hit-tests into the bar host's views. The host's frame is sized for the centre panel and covers most of the screen, so its frame is never the test. The Edge glow strip does not count while the bar is shown. A tap that closes an open panel or a tip does not tuck the bar, because both are blockers. A touch on the Docklet restarts the 3 s countdown and cancels a pending outside-touch tuck. Further outside touches do not restart that tuck. The tuck is stored as the user override.

Blockers hold the tuck: an open panel, the keyboard, a drag or settle in progress, a bar that is not shown, any TipKit tip on screen, R1 or Docklet (`tipShown`), VoiceOver (`voiceOver`), and the always-shown setting (`alwaysShown`). While a blocker holds, an outside touch starts no tuck. Clearing the last blocker restarts the 3 s countdown from that moment.

`DockletAutoHide` is the pure policy, and `DockletTouchObserver` feeds it the touches.

**Quiet hide.** The auto-hide tuck settles on a softer spring, with no haptic. The content inside the glass stays visible.

**Keyboard tuck.** A rising keyboard tucks a shown bar on the quiet settle, with no tip (`TabBarFoldController.setKeyboardUp(_:tucksShownBar:)`). An open panel, a drag or VoiceOver prevents it. While the keyboard is up, a tucked bar has no Edge glow or Grab zone.

**Peek.** The first tuck that lands in a launch, user or auto-hide, starts a peek. A keyboard tuck does not start one. 700 ms later the hide progress goes from 1 to 0.86 and back to 1 over 400 ms, out and back on a cosine. The peek follows the same pose path as a pull, so the bar's top end shows about 15 to 20 pt past the edge. It plays once per launch. A drag from the Grab zone or a restore cancels it. It is off under Reduce Motion. A Tucked bar at rest takes no touches, Peek included, so a tap on the end that shows during the Peek reaches the content under it. A bar under a finger or in a settle takes touches.

### Adding a Path

A new Path adds one case to `DockletPath` and its own state type, as `DockletDrawbridgeState` does, and implements every `DockletPath` member. Keep `popoverArrowDirection` (`TabBarBottomChromeController.swift`) and `TabBarEdgeGlowView` in step with its edge.

The shared code keeps the release rules, the settles, the haptics, Auto-hide, the Reduce Motion fade, and the peek's depth and timing. The restore flick also measures inward from `edge`. Hidden is not a Path. It stays in `TabBarFoldController.hiddenTransform()`.

## Tips

Onboarding tips are TipKit tips. `TabBarTipController` is the only presenter, and it shows one popover at a time. The R1 tips point at the center button and the Status button in the Top bar. The Docklet tips point at the Edge glow. R1 tips need the Docklet shown and laid out, with no tab-root check. The chain status tip also needs the Top bar shown. Docklet tips need the bar tucked. So the two groups are never eligible together.

`TabBarTips.steps` lists the steps in order. `TabBarTipOrderedSequence` shows the first step whose tip should display.

### Docklet tips

- `DockletTuckedTip` shows the first time a swipe tuck lands. It explains how to bring the Docklet back.
- `DockletAutoHiddenTip` shows the first time an auto-hide tuck lands. It explains why the bar left. When it shows, it invalidates `DockletTuckedTip`, so the tucked tip never shows after the auto-hide tip.

**Trigger.** A landed tuck shows the tip for its `DockletTuckKind`, user or auto-hide. The chrome clears the tip when the bar leaves `tucked` and when any pan begins.

**Presentation.** The popover points at the Edge glow from the Path's edge. While a Docklet tip is up:

- A touch on the content outside the tip closes the tip and goes no further.
- A tap in the Grab zone does nothing, and the tip stays up.
- A drag from the Grab zone brings the Docklet back at once, and the tip closes when the drag begins.

**Tap.** A tap on the body of the tip closes it with `.tipClosed`, as on an R1 tip, so it does not return. The bar stays tucked. The Docklet tips have no close button.

**Return clears the tip.** Any return of the bar from `tucked` closes a Docklet tip: a drag from the Grab zone, a VoiceOver activation, opening the Scan panel from a screen (`openPanelShowingDocklet`), or a screen whose state is not `tucked`.

**Outside tap.** An outside tap closes the tip on screen, as described in Presentation. An R1 tip closes for good. A Docklet tip is shown once per device, so it does not return. Every tip stays a popover on compact width.

**Other closes.** A slot tap or a center panel opening invalidates the tip on screen (`retireForUserInteraction`). A panel opening or leaving the screen closes the popover without invalidating it. Such a tip stays eligible.

### R1 tips

The R1 tips keep their style: a tap on the body closes the tip, and there is no close button. A tap outside the tip also closes it. Their rules are described in `TabBarTipDefinitions.swift`.

### Shared rules

- **Once per device.** Both Docklet tips use `MaxDisplayCount(1)`. TipKit keeps the count and invalidations, so seen state lives in its datastore.
- **Blocks auto-hide.** Any tip on screen, R1 or Docklet, blocks Auto-hide.
- **Reset.** Debug Settings "Reset Tips" (`TESTNET_FEATURE` builds) resets the TipKit datastore on the next launch.

## Clearance and Safe Area

Clearance is the space at the bottom of a native screen that a Shown Docklet covers. The Docklet publishes it through the bottom safe area, so screens lay out on it. Two bottom insets stack, and they go on different controllers so they compose.

| Inset | Applied to |
|---|---|
| Bar clearance | the tab's `UINavigationController`, or the tab controller itself when there is none |
| Widget height | the top screen's controller, or added to the tab controller when there is no navigation controller |

The two change at different rates. The navigation controller is stable for the tab's lifetime, and the widget height follows the top screen. `TabBarWidgetController.updateContentSafeAreaInset(barClearance:fittingWidth:)` zeroes the widget inset on the screen it inset last, unless that screen is the one on screen. It then writes both insets.

**State-based rule.** The Clearance depends on the state the Docklet resolves to, not on the kind of screen.

- `TabBarVisibilityState.bottomClearance(bottomSafeAreaInset:)`: resting height minus the bottom safe area when Shown, 0 when Tucked or Hidden. `TabBarBottomChromeController.bottomClearance(for:)` applies it to the state a context resolves to; plus the bottom safe area, it sets the widgets' bottom offset.
- The Clearance goes on the tab's navigation controller. A tucked tab root, an open chat and a mounted product take none. The shelf and the center panel overlay content and leave it unchanged.
- Navigation lays out for the incoming screen alongside its transition, interactive pops and their cancellation included.
- A state committed in place (drag release, auto-hide, `openPanelShowingDocklet`) fires `onDockletStateCommitted`; `apply(_:)` does not. `MainTabBarViewController.applyDockletStateCommitted()` then animates the widgets and the Clearance with `DSTabBarStyle.animateCenterChange(in:_:)`, snapping under Reduce Motion. A main scroll view within the moved distance of its bottom keeps that distance, so its last rows follow the Docklet.
- `TabBarChromeSurfaceView` reads both safe-area insets from its superview, not from itself. The fold transforms the surface, and a transformed view's own insets change with the transform.

**Recalculation.** Three events recompute the insets from `container.selectedController`:

- The container's safe area changes (`MainTabBarViewController.viewSafeAreaInsetsDidChange()`).
- The chrome's safe area changes (`TabBarBottomChromeController.onBottomClearanceInvalidated`).
- A tab mounts (`TabBarContainer.onContentInsetInvalidated`).

Navigation and tab switches (`applyChrome(_:)`), the in-place commit, and widget attach and detach also run the same layout. Re-deriving from the selected controller stops a late `didShow` from a background tab pinning insets to a screen that is not on screen.

**Fold inputs.** The derived state and the screen change only through `TabBarBottomChromeController.apply(_:)`, which `applyChrome(_:)` calls. The inset path reads them but never writes them. `resolvedState(for:)` reads the user override and does not change it.

**No window.** `updateWidgetLayout` returns while the view has no window, so a `.fullScreen` presentation elsewhere does not produce bad insets. The last applied insets hold until the view reattaches.

### Hosted SwiftUI screens

A `UIHostingController` hands SwiftUI a new safe area without animation, so a SwiftUI screen jumps to a new Clearance in one frame. `SafeAreaFollowingHostingController<Content>` moves it on the Docklet's ease instead.

- It sets `safeAreaRegions = .keyboard`, and its root, `SafeAreaFollowingRoot`, applies `.ignoresSafeArea(.container)` (needed on iOS 18) and hands `view.safeAreaInsets` back through `.safeAreaPadding`.
- `applySafeAreaInsets()` writes the insets on every change. A subclass picks how through `bottomSafeAreaChange`: `animated` (default, on `DSTabBarStyle.centerEaseOut` when only the bottom changed, on screen, Reduce Motion off), `immediate`, or `held` (keeps the bottom inset until the subclass calls `applySafeAreaInsets()`).
- `viewIsAppearing` writes the insets without animation, so the first frame never lays out on zero insets.
- `WalletMainViewController` holds while the Collectibles peek is pressed or lifted, so the book lifts from where it was touched. It is `immediate` while a Pocket item is open, so the item flies back to the frame the Pocket reports. On iOS 18.6 the hold does not take on a tap.

Adopters: `WalletMainViewController` and `ThemeSelectionHostingController` (Settings theme screen, inside the tab container only in builds without `FEATURE_PRODUCTS`). Scroll-only, modal and window-root screens use a plain `UIHostingController`. A SwiftUI `ScrollView` takes the inset on SwiftUI's own animation, so the bottom pin leaves it alone.

## Top Bar

`TopBarView` sits right under the system status bar on every Tab, Mounted product, Pocket item and open chat, and on the message requests list, Send Payment and the amount screen. It is one view owned by the container, so it stays still while the screens under it change. It does not fold. A screen that shows the system navigation bar has no Top bar, so the two never show together.

**Layout.** The bar is 44 pt tall, with 40 pt controls and 10 pt side margins. The name pill is at the leading end, 8 pt after the Back button when there is one. The Status button is at the trailing end, as the bar's `accessoryView`, and the item's buttons sit before it, 8 pt apart. A long name ends in an ellipsis at least 8 pt before the first of them. The buttons keep their width.

**Which screens have it.** `AppNavigationController.bar` decides for every screen of a stack. The container sets it to `containerTopBar` on each tab's stack. The default, `stackTopBar`, gives the stack a Top bar of its own. `system` keeps the system navigation bar and is for debug stacks. A screen has no say in it. `UIViewController.showsSystemNavigationBar` is true only in a `system` stack. A Mounted product always has the Top bar.

**Safe area.** Each screen with the Top bar carries the inset in its own `additionalSafeAreaInsets.top`: `TopBarView.safeAreaHeight`, 52 pt, the bar and an 8 pt gap. The container has no inset of its own. A push or a pop shows two screens at once, and each keeps the inset it had.

- `AppNavigationController.applyTopBarSafeArea(to:)` puts the inset on the screens of a stack as they are pushed or set, before they load. In a page sheet the inset is 62 pt, because the bar starts 10 pt lower. In a `system` stack it is zero.
- `mountSPA(for:)` puts it on a product. The product reads it through `env(safe-area-inset-top)`.
- `chromeController` always has it, so an open panel ends below the Top bar. On a screen without the Top bar the panel ends below the system navigation bar, which is about as tall, so the panel's room never changes during a transition.

**Showing and hiding.** `fadeTopBar(in:showing:alongside:)` fades `TopBarView`, the controls with their background, when only one of the two screens has the bar. It follows the finger during a back swipe. The bar keeps its content while it fades out. The end of the transition settles the bar for the screen that stays, so a cancelled swipe hides it again. `applyTopBar(for:)` settles it at once for a Tab switch or an unanimated change. A hidden bar takes no touches, VoiceOver skips it, and the chain status tip waits (`TabBarTips.isTopBarShown`).

**Content.** `makeTopBarItem(showing:)` describes the bar with a `TopBarItem`: a title, and optionally an image (the logo or an avatar), a menu, Back and buttons. For a screen above the root of its stack it uses `UIViewController.resolvedTopBarItem`, unless the screen is a Pocket item. A screen that needs a menu, an image, buttons or its own Back supplies an item through `TopBarItemProviding`, and calls `onTopBarItemChanged` when the item changes while it is open. Any other screen gets the default item: the title from its `navigationItem` and `topBarBack`. The default item loads the view first, because screens set their title in `viewDidLoad`. The bar does not follow a later change of that title.

- A Tab shows its name. A tap on it does nothing, and VoiceOver reads it as text.
- A Mounted product shows the logo and its name. A tap opens its menu, and the pill stays lit while the menu is open.
- A Pocket item shows Back and its title. Back pops the item with its own close animation, and does nothing while a transition runs. The title is text, as on a Tab.
- The message requests list has the default item, so it shows Back and its title. `topBarBack` pops the screen, and does nothing while a transition runs or when the screen is not on top. It is nil for the first screen of a stack.
- Send Payment shows Back, its title and the Scan button, which opens the scanner.
- The amount screen shows Back and its title. While a payment is being sent it has no Back and both system back swipes are off. It turns them off again in `viewDidAppear`, because the stack turns them on when the user returns to the Tab. As the first screen of a presented stack it has Close in place of Back, and neither while a payment is being sent.
- An open chat shows Back, the avatar and name, then Video and Call when the chat supports them. `ChatViewController` builds the item from the view models its presenter gives it. A tap on the name opens the contact menu. A chat without a menu shows plain text. During the push only Back shows. The name and buttons fade in after the push ends and the chat's data loads.

**Title changes.** The title fades over 324 ms, or over the length of the transition for a timed push or pop. While the bar is hidden or fades as a whole, the title changes at once. The pill's glass follows the width of the new title. Back slides and fades in or out over the same time, and the pill moves over with it. A name that appears where none was shown slides in from the left as it fades. With Reduce Motion they fade in place. Buttons fade in place. An avatar that loads under the same name replaces its letter without a fade of the pill. An item change during a push or a pop waits for the end of the transition, which binds the item again.

**Back swipe between two screens with the bar.** The content crossfades under the finger, and the Status button stays still. `beginCrossfade(to:)` lays a second `TopBarContentView` over the current one, `showCrossfadeTarget()` swaps their opacity alongside the transition, and `endCrossfade(isCancelled:)` drops one of them. The outgoing content is never changed, so a cancelled swipe shows it as it was. While a crossfade runs, `bind` does nothing, and the end of the transition binds the screen that stays. A Pocket item is the exception: its title stays until the finger lets go.

The left-edge swipe works on these screens although the system navigation bar is hidden, because `AppNavigationController` clears the delegate of `interactivePopGestureRecognizer`. UIKit's delegate refuses the swipe while the bar is hidden. From iOS 26 `HiddenBarBackSwipeDelegate` allows the swipe that starts anywhere on the content (`interactiveContentPopGestureRecognizer`) in the same way. The navigation controller installs it at the end of each transition.

**Glass.** Every control is a `TopBarButton` on `TopBarGlassView`, which draws the system's regular glass in a capsule, without a colour of the theme. The glass is light or dark with its context, and the content on it uses `monochrome` colours to match. Before iOS 26 it is a thin system blur with a hairline outline. A press swells the glass by 3 pt and brightens it. With Reduce Motion it only brightens.

**Touches.** Only a control takes a touch. Every other touch reaches the content under the bar.

**Status button.** `TopBarStatusButton` draws a `NetworksSummary`, which [Chain Status](chain-status.md#networks-summary) describes. VoiceOver reads "Networks" and any network in trouble. The chain status tip points at the button.

**Networks popover.** A tap on the Status button goes through the presenter to the wireframe, which gets `showNetworks(_:from:)` from `NetworksPopoverPresentable`. The container and the Presented product both use it, and each gives its own button as `StatusButtonOwning`. It is a system popover on iPhone too, with the size of its content, and it scrolls when the content does not fit. Like the bar's system menus it has no arrow, sits under its button, is light or dark with the bar and uses `monochrome` colours. It is not a `UIMenu`, which cannot show the signal bars. Before iOS 26 UIKit keeps it further from the screen's edge than its button. The presenter writes each update into a `ConnectionStatusSheetViewModel`, so an open popover stays current. The button stays lit while the popover is on screen.

**Background.** `TopBarView` holds its controls in a `TopBarControlsView`, internal to `PolkadotUI`, and is clear, so content shows between the controls. The scroll edge effect, or a wash before iOS 26, tints the system status bar and the first 20 pt of the bar. The effect grows to cover everything in the view of its interaction, so it has a view of its own without the controls in it. iOS 26 draws the effect only around labels, images and controls, so there that view holds a blank label. Over a product page it samples the page's colour. The bar turns light or dark with that colour, and elsewhere it follows the theme. From iOS 26 the web view takes the colour as its background, which tints the edge effect. Before that the wash has the theme's colour. Over a page that is dark in a light theme, or light in a dark one, the wash takes the page's colour and the bar's controller sets the system status bar's style to match.

**Order.** `installTopBar()` runs before `installChromeController()`, so the Docklet and its panels stay above the Top bar. Mounted children insert at index 0, so they sit below it.

**Stacks outside the container.** A sheet or a full-screen flow covers the container, so its `AppNavigationController` owns a `StackTopBar` (`AppNavigationController+TopBar.swift`). It is the same `TopBarView` without the Status button.

- A screen needs only its title. It supplies an item through `TopBarItemProviding` for buttons, a title that changes while it is open, or its own way out.
- The first screen of a presented stack has Close where deeper screens have Back. Close is a `TopBarItem.Back` with the `close` style, and it dismisses the stack.
- In a page sheet the bar starts 10 pt below the top of the sheet and has no tint behind it. In a full-screen stack it sits as on a Tab.
- The stack makes its bar in `viewWillAppear`, because only then is it known how the stack is presented. Set `modalPresentationStyle` and `bar` before presenting it. The insets of screens pushed earlier are corrected at the same time, before the first layout.
- A first screen with no title, buttons or Close has no bar and no inset. The start of onboarding is such a screen.
- The content fades with a push or a pop, and crossfades under the finger during a back swipe. A cancelled swipe restores it.
- A scanner's stack comes from `AppNavigationController.scanner(root:title:)`, which keeps the bar dark over the camera in every theme. Before iOS 26 its status bar has no wash.
- A flow that turns off the back swipe calls `setSystemBackSwipesEnabled(false)`, which also covers the iOS 26 swipe on the content.
- In funding every way back goes through the screen's presenter, because Back can do more than pop, such as stop a session that has not started. `FundingScreenController` runs the presenter's `back` from the bar, and the back swipes are off. SwiftUI's `navigationTitle` and `toolbar` do not reach the bar.

**Presented product.** A full-screen Presented product covers the container, so `SPASimplifiedViewController` holds a second `TopBarView`. It shows the same logo, name, menu and Status button as a Mounted product, and adds the same `TopBarView.safeAreaHeight` to its top safe area. Close app in the menu dismisses the product.

## Mounting and Re-tap

`TabBarContainer` mounts one child at a time, full bleed into the container's view.

A tap on the selected tab is a re-tap. `TabBarReselectionPolicy.action(for:)` checks these cases in order:

1. A modal is presented from the target, or there is no target: ignore.
2. The navigation stack is deeper than its root: pop to root.
3. Otherwise: scroll to top.

Scroll-to-top fires only at the tab root, so returning from a detail screen keeps the root's scroll position. `UIView.mainScrollView`, a private extension in `MainTabBarViewController.swift`, picks the scroll view by visible area, then vertical scrolling, then depth. A screen cannot nominate one.

While an SPA is mounted, a tap on the selected tab switches back to the tab. It is not treated as a re-tap.

## SPA Hosting

`TabBarContentSelection` is `.tab(Int)` or `.spa(UUID)`. An SPA is a peer of the tabs. It is not pushed onto a stack or presented over the container. `MainTabBarViewController` conforms to `SPAHosting`. `ModuleNavigator`, `ProductsNavigationRouter`, `SPAWireframe` and `ProductOpener` reach it through `UIApplication.shared.mainTabBarController`.

Opening a product with Browse:

1. `SPABrowserCoordinator.findOrCreateTab(for:)` matches on `dotDomain`. An existing tab with another page is navigated in place.
2. `SPAControllerPool` vends one `SPAViewController` per tab id.
3. `container.mountSPA(_:for:)` sets the selection to `.spa(id)` and shows the controller at once.
4. `applyChrome(.spa(controller))` uses `TabBarChromeContext.spa(_:)`, which derives `tucked`. The bar tucks, and the product takes no Clearance.

`presentProduct(page:)` is the one-shot path for funding products. In both builds it presents a page sheet. The product never enters the tab store, so closing it leaves no chip.

Without Browse, `openProduct(page:)` never mounts a product. It looks for a Presented product over the container first. `presentedProduct(_:)` walks the presentation chain with `firstPresentedProduct(where:)` and returns the first `SPASimplifiedViewController` for that product. Three cases follow.

- Same product already presented: `uncover(_:)` dismisses whatever covers it, then `navigate(to:)` moves it to the requested page. `SPASimplifiedViewController.navigate(to:)` skips the load when the target URL is the current one, so a repeated link does not reload the product.
- Another full-screen Presented product is open: an alert asks `Open <B>?` with `<A> will close.` and offers Cancel and Open. Open dismisses A and everything above it, then presents B when that dismissal completes. So at most one full-screen Presented product is open.
- Nothing presented: `presentFullScreenProduct(page:)` builds the product with `SPAViewFactory.createView(page:flowState:presentation:)` as `.fullScreen` and presents it on `UIWindow.keyWindow?.topmostViewController`.

Product sheets from `presentProduct(page:)` are not `.fullScreen`, so the alert rule ignores them. The same-product case still reuses one.

`ProductOpener.open(productId:)`, used by the game alarm and reminder auto-open, treats a Presented product like a Mounted product. It calls `uncover(_:)` and returns true only when something covered it. An auto-open therefore does not present a second copy or reload the product. If nothing covers it, `open(productId:)` returns false and does nothing else.

It never enters the tab store, so there is no Mounted product, no chip and no Selection pill move. The Close app item in its Top bar menu dismisses it through `SPAWireframe.dismiss(view:)`.

**Chips.** `MainTabBarInteractor` sends the open tabs to the presenter (`didReceiveSPATabs`). The presenter maps them through `SPATabChipViewModelFactory`, and the view passes them to the chrome as `TabBarShelfChip`. `applyChips()` runs on every mount and unmount, so the selected chip follows the mounted product.

**Unmounting.** `minimizeSPA()` returns to the last tab index. `closeSPA(tabId:)` drops the tab and minimizes only when that tab was mounted. The product game pill widget is detached while the product it counts down to is mounted.

## Adding a Tab

The bar has four fixed slots. `DSTabBarContainer` lays out exactly four slot views, so the count of tabs does not change the layout. To add a tab that fits in the existing four slots:

1. Add a case to `TabBarItem` with a localized `title` and an image.
2. Build its controller in `TabFactory.view(for:)`.
3. Add an entry to `AccessibilityID.Tab` so that `AccessibilityID.Tab.item(for:)` returns it.
4. Place the new slot in `MainTabBarPresenter.slots` in both `#if FEATURE_PRODUCTS` arms, with Browse and without Browse. Its position in each list is its position in the bar.

A fifth slot needs `DSTabBarContainer` to take a fifth view. Items past the fourth are not rendered, and a missing fourth item leaves a blank column.

## Gotchas

- **Size the center panel from the chrome's width.** The hosting view has zero width when the chrome first lays out. A height computed from it starts the scan panel at the wrong size. SwiftUI then routes the first taps on the embedded UIKit panel to its own host view, so the search field ignores them until the panel is reopened.
- **Scan has no slot. Connection status has one only without Browse.** `TabBarAction.scan` has no bar slot in either build, so the center control opens it. With Browse, `TabBarAction.connectionStatus` has no slot. The shelf's top row opens it through `onShelfConnectionStatusTapped`, so the `.connectionStatus` branch of `handleAction` is not reached from a slot tap. Without Browse that branch is the Network slot, and it toggles the Shelf.
