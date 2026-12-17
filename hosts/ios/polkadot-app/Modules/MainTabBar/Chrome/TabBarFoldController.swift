// swiftlint:disable file_length
import UIKit
import DesignSystem
import PolkadotUI

/// Owns the tab bar's visibility state machine and the transform that realises it. The chrome
/// keeps view installation and layout; this decides which state applies and drives the offset.
@MainActor
final class TabBarFoldController {
    /// Spacing of the poses in a quiet tuck's render-server copy, one per display refresh at 60 Hz.
    private static let settleCopyFrameInterval: TimeInterval = 1.0 / 60
    /// Seconds the Docklet stays shown after Settings closes before the auto-hide introduction glides it away.
    private static let introductionDelay: TimeInterval = 0.3

    private unowned let foldSurface: UIView

    /// Bounds of the chrome's own full-bleed view; every distance derives from it.
    private let chromeBounds: () -> CGRect
    /// The bottom safe area inset the resting bar's gap depends on.
    private let bottomSafeAreaInset: () -> CGFloat
    private let outputs: Outputs

    private(set) var state: TabBarVisibilityState = .shown
    /// Set together with the offset, so it can lead `state` during an interactive transition.
    private(set) var isTucked = false

    private var foldDerived: TabBarFoldDerived = .none
    /// The keyboard is up. It covers the bar's resting place, so a tucked bar shows no Edge glow or Grab zone.
    private var isKeyboardUp = false
    /// The user keeps the Docklet always shown, so no drag may fold it.
    private var isAlwaysShown = false
    /// The user has just turned auto-hide on in Settings. The next auto-hide tuck glides to the edge, and its landing
    /// pulses the Edge glow. Any other move away from shown drops it.
    private var introducesAutoHide = false
    /// The introduction's glide is running, so its landing pulses the Edge glow.
    private var pulsesGlowOnLanding = false
    private weak var navigationScreen: UIViewController?
    /// The user's tuck or restore. Only a tucked value carries across navigation.
    private var userOverride: TabBarFoldOverride = .none
    private var motion = DockletMotion()
    /// The content fade target last sent to the chrome. Sent only when a transition changes it.
    private var emittedContentFade: DockletContentFadeTarget = .shown
    /// Decides when the auto-hide tucks the bar. The drag, settle and state blockers are read from this controller.
    private var autoHide = DockletAutoHide(startedAt: CACurrentMediaTime())
    /// The one wake-up that runs the auto-hide tuck at its deadline.
    private var autoHideTask: Task<Void, Never>?
    /// The kind of tuck whose settle is running. It is announced when the settle lands tucked.
    private var pendingTuckKind: DockletTuckKind?
    /// The peek that plays once per session after the first tuck lands.
    private var peek = DockletPeek()
    /// The wake-up that starts the peek after its delay.
    private var peekTask: Task<Void, Never>?
    /// The wake-up that lands a quiet tuck when its render-server copy ends.
    private var settleCopyTask: Task<Void, Never>?
    /// A finger is on the bar, from the start of a drag to its release.
    private var isDragging = false
    private var displayLink: CADisplayLink?
    private var foldAnimator: UIViewPropertyAnimator?
    private var foldOffsetWidth: CGFloat?
    private var outsidePose = OutsidePose.settled
    private let heavyImpact = UIImpactFeedbackGenerator(style: .heavy)
    private let mediumImpact = UIImpactFeedbackGenerator(style: .medium)
    private let selectionFeedback = UISelectionFeedbackGenerator()

    init(
        foldSurface: UIView,
        chromeBounds: @escaping () -> CGRect,
        bottomSafeAreaInset: @escaping () -> CGFloat,
        outputs: Outputs
    ) {
        self.foldSurface = foldSurface
        self.chromeBounds = chromeBounds
        self.bottomSafeAreaInset = bottomSafeAreaInset
        self.outputs = outputs
    }

    deinit {
        MainActor.assumeIsolated {
            foldAnimator?.cancelInPlace()
            displayLink?.invalidate()
            autoHideTask?.cancel()
            peekTask?.cancel()
            settleCopyTask?.cancel()
        }
    }

    func update(context: TabBarChromeContext) {
        if context.screen !== navigationScreen {
            userOverride = state.carriedOverride(isAlwaysShown: isAlwaysShown)
        }
        foldDerived = context.foldDerived
        navigationScreen = context.screen
    }

    /// Re-applies the current state after a width change, unanimated. Returns false when the
    /// width is unchanged and nothing needed doing.
    @discardableResult
    func reapplyForWidthChange() -> Bool {
        guard !isNavigationCarrying, chromeBounds().width != foldOffsetWidth else { return false }
        foldOffsetWidth = chromeBounds().width
        applyVisibility(state, from: state, animated: false, isUserDriven: false)
        rescheduleAutoHide()
        return true
    }

    /// Resolves the visibility state a context would settle on, without committing it, used to
    /// drive the offset alongside a navigation transition.
    func resolvedState(for context: TabBarChromeContext) -> TabBarVisibilityState {
        let override = context.screen === navigationScreen
            ? userOverride
            : state.carriedOverride(isAlwaysShown: isAlwaysShown)
        return TabBarVisibilityState(
            derived: context.foldDerived,
            override: override,
            isAlwaysShown: isAlwaysShown,
            isKeyboardUp: isKeyboardUp
        )
    }

    /// Moves the chrome toward `state` in sync with a navigation transition. Unlike `apply(state:)`
    /// it runs no animator or display link of its own, so the caller's transition coordinator owns the timing.
    /// A quiet tuck whose copy already plays on the render server keeps playing when the transition also tucks,
    /// since stopping it would hold the bar still until the incoming screen has built.
    func setInteractiveTarget(_ state: TabBarVisibilityState) {
        if state == .tucked, foldSurface.layer.isPlayingDockletSettleCopy {
            return
        }
        outsidePose = .interpolated
        isTucked = state == .tucked
        stopMotion()
        motion.snap(to: state == .tucked ? .tucked : .shown)
        syncContentFade()
        writeTransform(pose(for: state))
        rescheduleAutoHide()
    }

    /// Shifts the docklet pose by `offset` along the screen's x axis, so a navigation transition can carry the bar
    /// with the screen that shows it. An offset of 0 writes the plain pose.
    func setNavigationOffset(_ offset: CGFloat) {
        stopMotion()
        writeTransform(dockletTransform().concatenating(CGAffineTransform(translationX: offset, y: 0)))
    }

    /// Holds every other pose writer while a navigation transition carries the Docklet. The user's choices, the
    /// keyboard and the auto-hide are still recorded; the apply that follows `endNavigationCarry` acts on them.
    func beginNavigationCarry() {
        outsidePose = .carried
    }

    /// Ends the carry. The next apply runs even when the state is unchanged, so it replaces the carried pose.
    func endNavigationCarry() {
        outsidePose = .interpolated
    }

    /// Records the user's choice for the current screen and moves the bar to it. Tapping a tucked bar restores it.
    func setUserOverride(_ override: TabBarFoldOverride) {
        guard state != .hidden else { return }
        userOverride = override
        apply(state: policyState, isUserDriven: true)
    }

    func foldPanBegan(location: CGPoint) {
        prepareDrag()
        motion.begin(touch: location, time: CACurrentMediaTime(), geometry: geometry)
        syncContentFade()
    }

    /// A touch in the Grab zone catches a tucked bar, or one still settling toward tucked, and turns it to the finger.
    func grabPanBegan(location: CGPoint) {
        prepareDrag()
        motion.beginAim(touch: location, time: CACurrentMediaTime(), geometry: geometry)
        syncContentFade()
    }

    func foldPanChanged(location: CGPoint, translation: CGVector) {
        guard !isNavigationCarrying else { return }
        if let haptic = motion.move(location: location, translation: translation, time: CACurrentMediaTime()) {
            playHaptic(haptic)
        }
        writeTransform(dockletTransform())
    }

    /// The release starts a settle that carries the finger's velocity. A change of state is recorded as the
    /// screen's override without restarting that settle.
    func foldPanEnded() {
        isDragging = false
        motion.end(time: CACurrentMediaTime(), geometry: geometry, reduceMotion: isReduceMotionEnabled)
        guard !isNavigationCarrying else { return }
        syncContentFade()
        if motion.isSettling {
            startSettling()
        }
        let tucks = motion.destination == .tucked
        guard tucks != (state == .tucked) else { return }
        userOverride = tucks ? .tucked : .shown
        pendingTuckKind = tucks ? .user : nil
        commit(tucks ? .tucked : .shown)
    }

    /// Whether a pan with `translation` may fold the Docklet. A bar still settling takes a wider cone.
    func acceptsPan(translation: CGVector) -> Bool {
        !isAlwaysShown && !isNavigationCarrying && motion.acceptsPan(translation: translation)
    }

    /// Whether a drag from the Grab zone may bring the Docklet back.
    var acceptsGrabPan: Bool {
        !isAlwaysShown && !isNavigationCarrying
    }

    /// The screen edge the Docklet rests past when tucked.
    var edge: DockletEdge {
        motion.edge
    }

    func refresh() {
        apply(state: policyState)
    }

    /// Ends a running settle at its rest when Reduce Motion turns on, so the rest of it does not swing.
    func reduceMotionChanged() {
        guard isReduceMotionEnabled, motion.isSettling, !isNavigationCarrying else {
            return
        }
        stopSettling()
        motion.snap(to: motion.destination)
        syncContentFade()
        writeTransform(dockletTransform())
    }

    /// Feeds a touch to the auto-hide. A touch on the Docklet cancels the peek. A touch outside tucks the Docklet
    /// at once unless a blocker holds; the blockers are synced first, so a drag or settle that already ended never
    /// drops that tuck.
    func recordTouch(isOnDocklet: Bool) {
        if isOnDocklet {
            cancelPeek()
        }
        syncAutoHideBlockers()
        autoHide.touch(isOnDocklet: isOnDocklet, at: CACurrentMediaTime())
        rescheduleAutoHide()
    }

    /// Feeds a hardware key press to the auto-hide, which restarts the idle countdown.
    func recordKeyPress() {
        autoHide.keyPress(at: CACurrentMediaTime())
        rescheduleAutoHide()
    }

    /// Holds or releases an auto-hide blocker that the chrome owns, such as an open panel or the keyboard.
    func setAutoHideBlocked(_ blocker: DockletHideBlocker, _ isBlocked: Bool) {
        autoHide.setBlocked(blocker, isBlocked, at: CACurrentMediaTime())
        rescheduleAutoHide()
    }

    /// Turns the always-shown setting on or off. Turning it on restores a tucked Docklet to Shown along its Path and
    /// drops any tuck the user chose. Turning it off introduces auto-hide; until the introduction tucks, a Shown
    /// Docklet
    /// on a tucked-derived screen stays Shown as the screen's override.
    func setAlwaysShown(_ isOn: Bool) {
        let turnsAutoHideOn = isAlwaysShown && !isOn
        isAlwaysShown = isOn
        setAutoHideBlocked(.alwaysShown, isOn)
        if isOn {
            introducesAutoHide = false
            userOverride = .none
            apply(state: policyState, isUserDriven: true)
        } else if state == .shown, foldDerived == .tucked {
            userOverride = .shown
        }
        if turnsAutoHideOn {
            introduceAutoHide(at: CACurrentMediaTime())
        }
    }

    /// Settings holds the auto-hide while it is open, so the touch that closes it does not tuck the Docklet. Once it
    /// closes after the user turned auto-hide on, the introduction is due shortly.
    func setSettingsSheetOpen(_ isOpen: Bool) {
        let now = CACurrentMediaTime()
        autoHide.setBlocked(.settingsSheet, isOpen, at: now)
        if !isOpen, introducesAutoHide {
            introduceAutoHide(at: now + Self.introductionDelay)
        } else {
            rescheduleAutoHide()
        }
    }

    /// The Settings tab holds the auto-hide too, so the tap that turns auto-hide off leaves a Shown Docklet in place.
    func setSettingsTabSelected(_ isSelected: Bool) {
        setAutoHideBlocked(.settingsTab, isSelected)
    }

    /// Records whether the keyboard is up, which blocks the auto-hide. A rising keyboard tucks a shown bar on the
    /// quiet settle when `tucksShownBar` allows it, and the Edge glow and Grab zone stay away until it drops.
    /// While always shown, a falling keyboard settles the bar back to Shown.
    func setKeyboardUp(_ isUp: Bool, tucksShownBar: Bool) {
        setAutoHideBlocked(.keyboardUp, isUp)
        guard isUp != isKeyboardUp else { return }
        isKeyboardUp = isUp
        if isUp, tucksShownBar, state == .shown, !isDragging, !UIAccessibility.isVoiceOverRunning {
            tuckQuietly(announcing: nil)
        } else if !isUp, isAlwaysShown {
            releaseKeyboardTuck()
        } else if state == .tucked, !isDragging, !motion.isSettling, !isNavigationCarrying {
            writeTransform(dockletTransform())
        }
    }
}

private extension TabBarFoldController {
    var isReduceMotionEnabled: Bool {
        UIAccessibility.isReduceMotionEnabled
    }

    var policyState: TabBarVisibilityState {
        TabBarVisibilityState(
            derived: foldDerived,
            override: userOverride,
            isAlwaysShown: isAlwaysShown,
            isKeyboardUp: isKeyboardUp
        )
    }

    var isRestingTucked: Bool {
        state == .tucked && !isDragging && !motion.isSettling
    }

    var geometry: DockletGeometry {
        let bounds = chromeBounds()
        let rowWidth = DSTabBarStyle.rowWidth(inAvailableWidth: bounds.width)
        let bottomGap = DSTabBarStyle.bottomGap(bottomSafeAreaInset: bottomSafeAreaInset())
        let dockFrame = CGRect(
            x: DSTabBarStyle.rowMaxX(inAvailableWidth: bounds.width) - rowWidth,
            y: bounds.height - bottomGap - DSTabBarStyle.height,
            width: rowWidth,
            height: DSTabBarStyle.height
        )
        return DockletGeometry(dockFrame: dockFrame, bounds: bounds)
    }

    func apply(state newState: TabBarVisibilityState, isUserDriven: Bool = false) {
        guard !isNavigationCarrying, newState != state || outsidePose == .interpolated else {
            return
        }
        outsidePose = .settled

        let previous = state
        commit(newState)
        applyVisibility(newState, from: previous, animated: true, isUserDriven: isUserDriven)
        rescheduleAutoHide()
    }

    func commit(_ newState: TabBarVisibilityState) {
        state = newState
        isTucked = newState == .tucked
        if newState != .tucked {
            cancelPeek()
            pulsesGlowOnLanding = false
        }
        outputs.state(newState)
        if newState != .shown {
            introducesAutoHide = false
            outputs.closePanel()
        }
    }

    func applyVisibility(
        _ state: TabBarVisibilityState,
        from previous: TabBarVisibilityState,
        animated: Bool,
        isUserDriven: Bool
    ) {
        foldOffsetWidth = chromeBounds().width
        stopSettling()
        cancelFoldAnimator()
        defer { syncContentFade() }

        let rest: DockletRest = state == .tucked ? .tucked : .shown
        guard animated, !previous.isOffScreenSwap(to: state) else {
            motion.snap(to: rest)
            writeTransform(pose(for: state))
            return
        }
        guard state != .hidden, previous != .hidden else {
            motion.snap(to: rest)
            animateSlide(to: pose(for: state))
            return
        }
        motion.settle(
            to: rest,
            now: CACurrentMediaTime(),
            isUserDriven: isUserDriven,
            reduceMotion: isReduceMotionEnabled
        )
        startSettling()
    }

    /// Slides between the hidden pose and a docklet pose with a plain spring, since the display link only drives
    /// the docklet pose.
    func animateSlide(to transform: CGAffineTransform) {
        guard !isReduceMotionEnabled else {
            writeTransform(transform)
            return
        }
        let animator = UIViewPropertyAnimator(duration: 0.45, dampingRatio: 0.85) { [weak self] in
            self?.writeTransform(transform)
        }
        animator.addCompletion { [weak self] _ in
            self?.foldAnimator = nil
        }
        foldAnimator = animator
        animator.startAnimation()
    }

    /// Readies the feedback generators and stops whatever was moving the bar, before a drag takes it over.
    func prepareDrag() {
        heavyImpact.prepare()
        mediumImpact.prepare()
        selectionFeedback.prepare()
        cancelFoldAnimator()
        stopSettling()
        cancelPeek()
        pendingTuckKind = nil
        pulsesGlowOnLanding = false
        isDragging = true
        rescheduleAutoHide()
    }

    /// Stops every source that writes the pose, so a pose written next is not overwritten.
    func stopMotion() {
        stopSettling()
        cancelFoldAnimator()
        cancelPeek()
    }

    func cancelFoldAnimator() {
        let previous = foldAnimator
        foldAnimator = nil
        previous?.cancelInPlace()
    }

    func startSettling() {
        guard displayLink == nil else { return }
        let frameTarget = DisplayLinkFrameTarget { [weak self] link in
            self?.tickSettle(at: link.targetTimestamp)
        }
        let link = CADisplayLink(target: frameTarget, selector: #selector(DisplayLinkFrameTarget.frame(_:)))
        link.add(to: .main, forMode: .common)
        displayLink = link
    }

    /// Stops the display link, or the render-server copy and its wake-up. The copy runs on the spring's clock, so
    /// the settle first moves to the present, which is the pose on screen.
    func stopSettling() {
        displayLink?.invalidate()
        displayLink = nil
        settleCopyTask?.cancel()
        settleCopyTask = nil
        if foldSurface.layer.stopDockletSettleCopy() {
            advanceSettle(to: CACurrentMediaTime())
        }
    }

    /// Plays the quiet tuck's poses on the render server, on the spring's clock, which the first tick starts.
    /// No display link ticks meanwhile: one wake-up at the copy's end lands the settle. The Edge glow fades in
    /// over the same time.
    func playSettleCopy(from now: TimeInterval) {
        _ = motion.tick(now: now)
        let frames = motion.settleFrames(from: now, interval: Self.settleCopyFrameInterval)
        guard frames.count > 1 else {
            startSettling()
            return
        }
        let duration = Double(frames.count - 1) * Self.settleCopyFrameInterval
        foldSurface.layer.playDockletSettleCopy(
            poses: frames.map { dockletTransform(of: $0) },
            duration: duration,
            from: now
        )
        outputs.glow(motion.edgeGlowRect(geometry: geometry), isKeyboardUp ? .fadeOut : .fadeIn(duration))
        settleCopyTask = Task.delayed(by: duration) { [weak self] in
            self?.settleCopyEnded()
        }
    }

    /// Lands the settle once its copy has played. A settle still short of its rest finishes on the display link.
    func settleCopyEnded() {
        settleCopyTask = nil
        stopSettling()
        if motion.isSettling {
            startSettling()
        }
    }

    func tickSettle(at time: CFTimeInterval) {
        assert(motion.contentFadeTarget == emittedContentFade)
        advanceSettle(to: time)
        if peek.isOver(at: CACurrentMediaTime()) {
            peek.stop()
        }
        if !motion.isSettling, !peek.isPlaying {
            stopSettling()
        }
    }

    /// Moves the settle to `time` and writes its pose. A settle that lands there is announced. A caller may sit in
    /// an animation block, which must not animate the pose.
    func advanceSettle(to time: CFTimeInterval) {
        let wasSettling = motion.isSettling
        let haptic = motion.tick(now: time)
        UIView.performWithoutAnimation { writeTransform(dockletTransform()) }
        if let haptic {
            playHaptic(haptic)
        }
        if wasSettling, !motion.isSettling {
            settleLanded()
        }
    }

    func playHaptic(_ haptic: DockletHaptic) {
        switch haptic {
        case .heavy:
            heavyImpact.impactOccurred()
        case .medium:
            mediumImpact.impactOccurred()
        case .selection:
            selectionFeedback.selectionChanged()
        }
    }

    /// The only writer of the chrome's transform. The Edge glow and Grab zone follow the same progress. While the
    /// keyboard is up, neither is shown. A tucked bar at rest takes no touches, so a tap on its end, which shows
    /// during the peek, reaches the content under it.
    func writeTransform(_ transform: CGAffineTransform) {
        foldSurface.transform = transform
        foldSurface.isUserInteractionEnabled = !isRestingTucked
        outputs.glow(motion.edgeGlowRect(geometry: geometry), isKeyboardUp ? .fadeOut : glowOpacity)
        let showsGrabZone = motion.destination == .tucked && !isKeyboardUp
        outputs.grabZone(showsGrabZone ? motion.grabZoneRect(geometry: geometry) : .zero)
    }

    /// Sends the content fade target to the chrome when a transition has changed it. Called only from the transition
    /// sites, so a tick never sends it.
    func syncContentFade() {
        guard motion.contentFadeTarget != emittedContentFade else {
            return
        }
        emittedContentFade = motion.contentFadeTarget
        outputs.contentFade(emittedContentFade)
    }

    /// The Edge glow follows the hide progress while a finger drags the bar or it settles toward tucked. A settle
    /// toward shown fades it out instead. A Reduce Motion fade crosses the glow with the content.
    var glowOpacity: TabBarEdgeGlowOpacity {
        if motion.isFading {
            return .progress(1 - motion.contentOpacity)
        }
        return isDragging || motion.destination == .tucked ? .progress(motion.progress) : .fadeOut
    }

    /// The docklet pose about the centre of the full-bleed chrome, which is where the chrome's transform is anchored.
    func dockletTransform() -> CGAffineTransform {
        dockletTransform(of: motion, progressDip: peek.progressDip(at: CACurrentMediaTime()))
    }

    /// The pose of `motion` about the same centre. A sampled frame of a settle passes no peek dip.
    func dockletTransform(of motion: DockletMotion, progressDip: CGFloat = 0) -> CGAffineTransform {
        let bounds = chromeBounds()
        return motion.transform(
            geometry: geometry,
            anchor: CGPoint(x: bounds.midX, y: bounds.midY),
            progressDip: progressDip
        )
    }

    func hiddenTransform() -> CGAffineTransform {
        CGAffineTransform(translationX: -DSTabBarStyle.rowMaxX(inAvailableWidth: chromeBounds().width), y: 0)
    }

    func pose(for state: TabBarVisibilityState) -> CGAffineTransform {
        state == .hidden ? hiddenTransform() : dockletTransform()
    }

    /// Tucks the bar on the quiet settle, with no haptic. The tuck is recorded as the screen's override, as a swipe is.
    /// A tuck with no kind is not announced, so it shows no tip and arms no peek. The auto-hide introduction glides
    /// on the display link instead, so the Edge glow follows the bar to the edge.
    func tuckQuietly(announcing kind: DockletTuckKind?, introducing: Bool = false) {
        guard !isNavigationCarrying else {
            return
        }
        userOverride = .tucked
        pendingTuckKind = kind
        pulsesGlowOnLanding = introducing
        commit(.tucked)
        cancelFoldAnimator()
        stopSettling()
        let now = CACurrentMediaTime()
        if introducing {
            motion.glide(to: .tucked, now: now, reduceMotion: isReduceMotionEnabled)
        } else {
            motion.quietSettle(to: .tucked, now: now, reduceMotion: isReduceMotionEnabled)
        }
        syncContentFade()
        if isReduceMotionEnabled || introducing {
            startSettling()
        } else {
            playSettleCopy(from: now)
        }
        rescheduleAutoHide()
    }

    /// Drops the keyboard tuck and settles along the Path to the policy state, which is Shown while always shown.
    func releaseKeyboardTuck() {
        userOverride = .none
        apply(state: policyState)
    }

    /// A settle has landed. A tuck that lands tucked is announced, and the session's first one arms the peek.
    func settleLanded() {
        if let kind = pendingTuckKind, state == .tucked {
            outputs.tuckLanded(kind)
            if pulsesGlowOnLanding, !isKeyboardUp {
                outputs.glowPulse()
            }
            armPeek()
        }
        pendingTuckKind = nil
        pulsesGlowOnLanding = false
        rescheduleAutoHide()
    }

    func armPeek() {
        guard !isReduceMotionEnabled, peek.arm() else {
            return
        }
        peekTask = Task.delayed(by: DockletPeek.delaySeconds) { [weak self] in
            self?.startPeek()
        }
    }

    func startPeek() {
        peekTask = nil
        guard !isNavigationCarrying else {
            return
        }
        peek.start(at: CACurrentMediaTime())
        startSettling()
    }

    /// Ends the peek, including one still waiting for its delay. An armed peek never plays again.
    func cancelPeek() {
        peekTask?.cancel()
        peekTask = nil
        peek.stop()
    }

    /// Cancels the pending wake-up and, unless a blocker holds, sleeps one wake-up until the auto-hide deadline.
    func rescheduleAutoHide() {
        autoHideTask?.cancel()
        autoHideTask = nil
        syncAutoHideBlockers()
        guard let deadline = autoHide.deadline else { return }
        autoHideTask = Task.delayed(by: max(0, deadline - CACurrentMediaTime())) { [weak self] in
            self?.autoHideFired()
        }
    }

    /// Makes the introduction's glide due at `time`. A Settings sheet holds it until the sheet closes, and any blocker
    /// other than Settings skips it.
    func introduceAutoHide(at time: TimeInterval) {
        syncAutoHideBlockers()
        introducesAutoHide = !autoHide.isBlocked(ignoring: [.settingsTab, .settingsSheet])
        autoHide.hide(at: time)
        rescheduleAutoHide()
    }

    func autoHideFired() {
        autoHideTask = nil
        syncAutoHideBlockers()
        guard autoHide.isDue(at: CACurrentMediaTime()) else {
            rescheduleAutoHide()
            return
        }
        tuckQuietly(announcing: .autoHide, introducing: introducesAutoHide)
    }

    /// The drag, settle and state blockers, which change inside this controller.
    func syncAutoHideBlockers() {
        let now = CACurrentMediaTime()
        autoHide.setBlocked(.motionRunning, isDragging || motion.isSettling, at: now)
        autoHide.setBlocked(.notShown, state != .shown, at: now)
    }
}

private extension TabBarFoldController {
    /// A pose written outside `apply(state:)`.
    enum OutsidePose {
        case settled
        /// A navigation transition moved the bar, so the next apply replaces its pose even when the state is unchanged.
        case interpolated
        /// A navigation transition carries the Docklet, so only the carry writes its pose.
        case carried
    }

    var isNavigationCarrying: Bool {
        outsidePose == .carried
    }
}
