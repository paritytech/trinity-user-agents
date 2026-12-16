import UIKit
import SwiftUI
import PolkadotUI
import SnapKit

// MARK: - Layout

extension TabBarBottomChromeController {
    /// Installed before the chrome surface so the dim sits below the bar and the open panels. It spans the whole
    /// screen, which the bar's host does not, and takes no touches so the chrome's passthrough hit test skips it.
    func installDimLayer() {
        addChild(dimHost)
        view.addSubview(dimHost.view)
        dimHost.view.snp.makeConstraints { make in
            make.edges.equalToSuperview()
        }
        dimHost.didMove(toParent: self)
        dimHost.view.backgroundColor = .clear
        dimHost.view.isUserInteractionEnabled = false
        dimHost.safeAreaRegions = []
    }

    func installChromeSurface() {
        chromeSurface.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(chromeSurface)
        chromeSurface.snp.makeConstraints { make in
            make.edges.equalToSuperview()
        }
    }

    /// Sits above the chrome surface, so a tucked bar's glow is not moved by the bar's transform. It takes no touches.
    func installEdgeGlow() {
        edgeGlowView.alpha = 0
        edgeGlowView.accessibilityLabel = String(localized: .Common.tabBarShowAccessibilityLabel)
        edgeGlowView.accessibilityTraits = .button
        edgeGlowView.onAccessibilityActivate = { [weak self] in
            self?.foldController.setUserOverride(.shown)
        }
        view.addSubview(edgeGlowView)
    }

    func installOutsideTapRecognizer() {
        let recognizer = UITapGestureRecognizer(target: self, action: #selector(handleOutsideTap))
        recognizer.delegate = self
        view.addGestureRecognizer(recognizer)
    }

    /// Any direction drags a tucked bar out from its Grab zone. The pan shares the fold pan's handler.
    func installGrabRecognizer() {
        grabPanRecognizer.addTarget(self, action: #selector(handleFoldPan(_:)))
        grabPanRecognizer.delegate = self
    }

    /// Keeps the grab pan on the tab container's view, an ancestor of the content. A touch in the Grab zone hit-tests
    /// to the content, and the pan takes it over once the finger moves.
    func attachGrabRecognizer() {
        let container = view.superview
        guard grabPanRecognizer.view !== container else {
            return
        }
        grabPanRecognizer.view?.removeGestureRecognizer(grabPanRecognizer)
        container?.addGestureRecognizer(grabPanRecognizer)
    }

    func installKeyboardObserver() {
        NotificationCenter.default.addObserver(
            self,
            selector: #selector(handleKeyboardFrameChange(_:)),
            name: UIResponder.keyboardWillChangeFrameNotification,
            object: nil
        )
    }

    /// VoiceOver blocks the auto-hide while it runs. Reduce Motion is read live by each motion, so only its change is
    /// observed, to end a settle that is running.
    func installAccessibilityObservers() {
        handleVoiceOverStatusChange()
        NotificationCenter.default.addObserver(
            self,
            selector: #selector(handleVoiceOverStatusChange),
            name: UIAccessibility.voiceOverStatusDidChangeNotification,
            object: nil
        )
        NotificationCenter.default.addObserver(
            self,
            selector: #selector(handleReduceMotionStatusChange),
            name: UIAccessibility.reduceMotionStatusDidChangeNotification,
            object: nil
        )
    }

    /// A tucked bar is off screen, so VoiceOver reaches it through the Edge glow alone. Focus moves to the glow when
    /// the bar tucks, and to the bar when it comes back.
    func applyAccessibility(for state: TabBarVisibilityState) {
        let isTucked = state == .tucked
        chromeSurface.accessibilityElementsHidden = isTucked
        edgeGlowView.isAccessibilityElement = isTucked
        if isTucked {
            UIAccessibility.post(notification: .layoutChanged, argument: edgeGlowView)
        } else if state == .shown {
            UIAccessibility.post(notification: .layoutChanged, argument: chromeSurface)
        }
    }

    /// Reports each touch in the window to the auto-hide. The observer never recognizes, so no touch is taken.
    func installTouchObserver() {
        dockletTouchObserver.onTouchBegan = { [weak self] touch in
            self?.observeTouch(touch)
        }
    }

    /// Keeps the touch observer on the window that holds the chrome, which exists only once the chrome is laid out.
    func attachTouchObserver() {
        let window = view.window
        guard dockletTouchObserver.view !== window else {
            return
        }
        dockletTouchObserver.view?.removeGestureRecognizer(dockletTouchObserver)
        window?.addGestureRecognizer(dockletTouchObserver)
    }

    /// Re-derives the lift on the centre ease, so a panel commit moves the bar with the centre control.
    func refreshKeyboardLift() {
        applyKeyboardLift(animation: UIAccessibility.isReduceMotionEnabled ? nil : DSTabBarStyle.centerEaseOut)
    }

    /// The bar's host is a fixed size, so this sets the region of it that accepts touches: the bar row plus
    /// the taller of the resting centre button's stand and the open panel's rise. The open panel is one value,
    /// so the centre panel and the shelf never both contribute a rise.
    func applyBarLiveHeight() {
        let rise: CGFloat =
            switch panelController.open {
            case .content(.scan):
                DSTabBarStyle.centerPanelRise(contentHeight: barModel.centerContentHeight)
            case .shelf:
                min(barModel.shelfContentHeight, barModel.availablePanelHeight)
            case nil,
                 .content:
                0
            }
        chromeSurface
            .setBarLiveHeight(
                DSTabBarStyle.height + max(DSTabBarStyle.centerButtonRestingRise, rise) + barModel.keyboardLift
            )
    }

    /// The room above the bar row down to the top safe area, which the chrome's own layout already measures,
    /// less whatever the keyboard lifts the bar by. It caps both the shelf's growth and the centre panel's height.
    func refreshAvailablePanelHeight() {
        let availableHeight = max(0, chromeSurface.restingPanelHeight - barModel.keyboardLift)
        guard availableHeight != barModel.availablePanelHeight else {
            return
        }
        barModel.availablePanelHeight = availableHeight
        applyBarLiveHeight()
    }

    func installBar() {
        addChild(barHost)
        chromeSurface.addBar(barHost.view)
        barHost.didMove(toParent: self)
        barHost.view.backgroundColor = .clear
        // The pinned bar geometry owns the home-indicator gap. The default safe area would apply it a second time.
        barHost.safeAreaRegions = []
        installCenterButtonAnchor()

        barModel.onSlotTapped = { [weak self] itemIndex in
            self?.handleSlotTap(itemIndex: itemIndex)
        }
        barModel.makeCenterContent = { [weak self] in
            guard let self else {
                return nil
            }
            if centerPanelContent == nil {
                centerPanelContent = makeCenterContent?()
            }
            return centerPanelContent
        }
        barModel.onCenterPanelOpenChanged = { [weak self] isOpen in
            self?.centerPanelOpenChanged(isOpen)
        }
        barModel.onCenterPanelCloseRequested = { [weak self] duration in
            self?.closeCenterPanel(duration: duration)
        }
        barModel.onShelfContentHeightChanged = { [weak self] in
            self?.applyBarLiveHeight()
        }
        barModel.onShelfChipTapped = { [weak self] id in
            self?.onChipTapped?(id)
        }
        barModel.onShelfChipCloseRequested = { [weak self] id in
            self?.onChipCloseRequested?(id)
        }
        barModel.onShelfSettingsTapped = { [weak self] in
            self?.onSettingsTapped?()
        }
        barModel.onShelfConnectionStatusTapped = { [weak self] in
            self?.onConnectionStatusTapped?()
        }

        let foldRecognizer = UIPanGestureRecognizer(target: self, action: #selector(handleFoldPan(_:)))
        foldRecognizer.delegate = self
        chromeSurface.addGestureRecognizer(foldRecognizer)

        // The resting centre button stands above the row, so its top has to be live before any layout pass.
        applyBarLiveHeight()
    }
}

private extension TabBarBottomChromeController {
    /// How far the keyboard covers the foot of the open centre panel's button.
    static let keyboardButtonOverlap: CGFloat = 4

    @objc func handleOutsideTap() {
        guard !foldController.isTucked else {
            return
        }
        panelController.setPanel(nil)
    }

    @objc func handleVoiceOverStatusChange() {
        foldController.setAutoHideBlocked(.voiceOver, UIAccessibility.isVoiceOverRunning)
    }

    @objc func handleReduceMotionStatusChange() {
        foldController.reduceMotionChanged()
    }

    /// The keyboard's duration drives the lift. The lift, the room above the bar and the filled panel's height
    /// change in one SwiftUI transaction, so the panel's top edge stays still. A zero duration or Reduce Motion
    /// applies them at once.
    @objc func handleKeyboardFrameChange(_ notification: Notification) {
        guard let userInfo = notification.userInfo,
              let frame = userInfo[UIResponder.keyboardFrameEndUserInfoKey] as? CGRect else {
            return
        }
        keyboardFrame = frame
        let isKeyboardUp = view.convert(frame, from: nil).minY < view.bounds.maxY
        foldController.setKeyboardUp(isKeyboardUp, tucksShownBar: panelController.open == nil)
        let duration = userInfo[UIResponder.keyboardAnimationDurationUserInfoKey] as? Double ?? 0
        let animates = duration > 0 && !UIAccessibility.isReduceMotionEnabled
        applyKeyboardLift(animation: animates ? .spring(duration: duration, bounce: 0) : nil)
    }

    /// Moves the bar to the lift the keyboard and scan panel call for, then re-declares the room above it.
    func applyKeyboardLift(animation: Animation?) {
        withAnimation(animation) {
            barModel.keyboardLift = currentKeyboardLift()
            refreshAvailablePanelHeight()
            refreshCenterContentHeight(animation: animation)
        }
    }

    /// While the scan panel's search is focused (the bar row is hidden for it), the bar moves up until the keyboard
    /// covers the centre button's foot by `keyboardButtonOverlap`. Any other keyboard, an unfocused search, or a
    /// closed panel returns the bar to rest.
    func currentKeyboardLift() -> CGFloat {
        guard panelController.open == .content(.scan), barModel.isBarHidden, let keyboardFrame else {
            return 0
        }
        let keyboardTop = view.convert(keyboardFrame, from: nil).minY
        let keyboardOverlap = max(0, view.bounds.maxY - keyboardTop)
        let restingHeight = DSTabBarStyle.restingHeight(bottomSafeAreaInset: view.safeAreaInsets.bottom)
        let buttonFootOffset = restingHeight - DSTabBarStyle.centerButtonFootFromRowTop
        let allowedOverlap = buttonFootOffset + Self.keyboardButtonOverlap
        return max(0, keyboardOverlap - allowedOverlap)
    }

    @objc func handleFoldPan(_ recognizer: UIPanGestureRecognizer) {
        switch recognizer.state {
        case .began:
            tipController.dockletTuckEnded()
            let location = recognizer.location(in: view)
            if isGrabPan(recognizer) {
                cancelContentGestures(under: recognizer)
                edgeGlowView.setHeld(true, animated: true)
                foldController.grabPanBegan(location: location)
            } else {
                foldController.foldPanBegan(location: location)
            }
        case .changed:
            let translation = recognizer.translation(in: view)
            foldController.foldPanChanged(
                location: recognizer.location(in: view),
                translation: CGVector(dx: translation.x, dy: translation.y)
            )
        case .ended,
             .cancelled:
            if isGrabPan(recognizer) {
                edgeGlowView.setHeld(false, animated: true)
            }
            foldController.foldPanEnded()
        default:
            break
        }
    }

    /// The tip popover points at the resting centre button. Its frame follows from the bar geometry, because the
    /// button is drawn in SwiftUI and has no view of its own.
    func installCenterButtonAnchor() {
        barHost.view.addLayoutGuide(centerButtonAnchorGuide)
        let buttonSize = DSTabBarStyle.centerButtonRestingRise + DSTabBarStyle.centerButtonFootFromRowTop
        centerButtonAnchorGuide.snp.makeConstraints { make in
            make.centerX.equalTo(barHost.view)
            make.bottom.equalTo(barHost.view).offset(DSTabBarStyle.centerButtonFootFromRowTop - DSTabBarStyle.height)
            make.size.equalTo(buttonSize)
        }
    }

    /// The pan that drags a tucked bar out of its Grab zone. The other pan sits on the bar.
    func isGrabPan(_ recognizer: UIGestureRecognizer) -> Bool {
        recognizer === grabPanRecognizer
    }

    /// A web view feeds touches to its page through recognizers of its own, which a failure requirement on pans does
    /// not stop. Disabling a recognizer cancels it, so the content under the drag gets a cancel when the drag begins.
    func cancelContentGestures(under recognizer: UIPanGestureRecognizer) {
        guard let container = recognizer.view else {
            return
        }

        let translation = recognizer.translation(in: container)
        let location = recognizer.location(in: container)
        let start = CGPoint(x: location.x - translation.x, y: location.y - translation.y)
        var current = container.hitTest(start, with: nil)

        while let view = current, view !== container {
            for contentRecognizer in view.gestureRecognizers ?? [] where contentRecognizer.isEnabled {
                contentRecognizer.isEnabled = false
                contentRecognizer.isEnabled = true
            }
            current = view.superview
        }
    }

    /// The tucked bar's Grab zone, which the fold controller publishes while tucked or settling toward tucked.
    func isInGrabZone(_ location: CGPoint) -> Bool {
        grabZone.contains(location)
    }

    /// A touch on the Docklet restarts its idle countdown and cancels a pending outside-touch tuck.
    func observeTouch(_ touch: UITouch) {
        foldController.recordTouch(isOnDocklet: isOnDocklet(touch))
    }

    /// A touch that hit-tests into the bar's host, which holds the open panel, counts as the Docklet. The host's empty
    /// area passes touches through, so it does not count.
    func isOnDocklet(_ touch: UITouch) -> Bool {
        touch.view?.isDescendant(of: barHost.view) ?? false
    }
}

// MARK: - UIGestureRecognizerDelegate

extension TabBarBottomChromeController: UIGestureRecognizerDelegate {
    func gestureRecognizer(_ recognizer: UIGestureRecognizer, shouldReceive touch: UITouch) -> Bool {
        guard recognizer is UIPanGestureRecognizer else {
            return touch.view === view
        }
        let touchIsInGrabZone = isInGrabZone(touch.location(in: view))
        if isGrabPan(recognizer) {
            return touchIsInGrabZone
        }
        return isOnDocklet(touch) && !touchIsInGrabZone
    }

    /// Only a drag that leads sideways folds the bar, so a vertical scroll past it is left alone. A hidden bar,
    /// an open panel and an Always shown bar take no drag.
    func gestureRecognizerShouldBegin(_ recognizer: UIGestureRecognizer) -> Bool {
        guard let pan = recognizer as? UIPanGestureRecognizer else {
            return true
        }
        guard !isGrabPan(pan) else {
            return foldController.acceptsGrabPan
        }
        guard foldController.state != .hidden, panelController.open == nil else {
            return false
        }
        let translation = pan.translation(in: view)
        return foldController.acceptsPan(translation: CGVector(dx: translation.x, dy: translation.y))
    }

    /// Inside the Grab zone the drag wins, so scrolling and the back swipe wait for the grab pan to fail. A
    /// screen-edge pan is left out, because the Wallet stack's back swipe already makes every pan wait for it.
    func gestureRecognizer(
        _ recognizer: UIGestureRecognizer,
        shouldBeRequiredToFailBy other: UIGestureRecognizer
    ) -> Bool {
        isGrabPan(recognizer) && other is UIPanGestureRecognizer && !(other is UIScreenEdgePanGestureRecognizer)
    }
}
