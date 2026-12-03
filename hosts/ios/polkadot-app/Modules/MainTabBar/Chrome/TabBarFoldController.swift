// swiftlint:disable file_length
import UIKit
import DesignSystem
import PolkadotUI

/// Owns the tab bar's visibility state machine and the transform that realises it. The chrome
/// keeps view installation and layout; this decides which state applies and drives the offset.
@MainActor
final class TabBarFoldController {
    /// Key of the pose animation that the render server plays for a quiet tuck.
    private static let renderServerSettleKey = "renderServerSettle"
    /// Spacing of the keyframes of a render-server settle, one per display refresh at 60 Hz.
    private static let renderServerFrameInterval: TimeInterval = 1.0 / 60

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
    /// A finger is on the bar, from the start of a drag to its release.
    private var isDragging = false
    private var displayLink: CADisplayLink?
    private var foldAnimator: UIViewPropertyAnimator?
    private var foldOffsetWidth: CGFloat?
    private var isFoldInterpolating = false
    /// Bumped when a render-server settle starts or stops, so the completion of an earlier settle does nothing.
    private var renderServerSettleGeneration = 0
    /// When the clock of the render-server settle that runs started. Nil while none runs.
    private var renderServerSettleClockStart: TimeInterval?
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
        }
    }

    func update(context: TabBarChromeContext) {
        if context.screen !== navigationScreen {
            userOverride = state.carriedOverride
        }
        foldDerived = context.foldDerived
        navigationScreen = context.screen
    }

    /// Re-applies the current state after a width change, unanimated. Returns false when the
    /// width is unchanged and nothing needed doing.
    @discardableResult
    func reapplyForWidthChange() -> Bool {
        guard chromeBounds().width != foldOffsetWidth else { return false }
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
            : state.carriedOverride
        return TabBarVisibilityState(derived: context.foldDerived, override: override)
    }

    /// Moves the chrome toward `state` in sync with a navigation transition. Unlike `apply(state:)`
    /// it runs no animator or display link of its own, so the caller's transition coordinator owns the timing.
    /// A quiet tuck already playing on the render server keeps playing when the transition also tucks, since
    /// stopping it would hold the bar still until the incoming screen has built.
    func setInteractiveTarget(_ state: TabBarVisibilityState) {
        if state == .tucked, renderServerSettleClockStart != nil {
            return
        }
        isFoldInterpolating = true
        isTucked = state == .tucked
        stopSettling()
        cancelFoldAnimator()
        cancelPeek()
        motion.snap(to: state == .tucked ? .tucked : .shown)
        syncContentFade()
        writeTransform(pose(for: state))
        rescheduleAutoHide()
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
        motion.acceptsPan(translation: translation)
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
        let wasSettlingOnRenderServer = renderServerSettleClockStart != nil
        stopRenderServerSettle()
        if wasSettlingOnRenderServer, motion.isSettling {
            startSettling()
        }
        guard isReduceMotionEnabled, motion.isSettling else {
            return
        }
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

    /// Records whether the keyboard is up, which blocks the auto-hide. A rising keyboard tucks a shown bar on the
    /// quiet settle when `tucksShownBar` allows it, and the Edge glow and Grab zone stay away until it drops.
    func setKeyboardUp(_ isUp: Bool, tucksShownBar: Bool) {
        setAutoHideBlocked(.keyboardUp, isUp)
        guard isUp != isKeyboardUp else { return }
        isKeyboardUp = isUp
        if isUp, tucksShownBar, state == .shown, !isDragging, !UIAccessibility.isVoiceOverRunning {
            tuckQuietly(announcing: nil)
        } else if state == .tucked, !isDragging, !motion.isSettling {
            writeTransform(dockletTransform())
        }
    }
}

private extension TabBarFoldController {
    var isReduceMotionEnabled: Bool {
        UIAccessibility.isReduceMotionEnabled
    }

    var policyState: TabBarVisibilityState {
        TabBarVisibilityState(derived: foldDerived, override: userOverride)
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
        guard newState != state || isFoldInterpolating else {
            return
        }
        isFoldInterpolating = false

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
        }
        outputs.state(newState)
        if newState != .shown {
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
        isDragging = true
        rescheduleAutoHide()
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

    func stopSettling() {
        stopRenderServerSettle()
        displayLink?.invalidate()
        displayLink = nil
    }

    /// Plays a quiet tuck's pose on the render server, sampled from the spring, and fades the Edge glow in over it.
    /// Main-thread work cannot stall the fold once it has started. The bar lands when the animation's transaction
    /// completes, not on a timer, since the animation starts at commit and the main thread may be busy until then.
    func startRenderServerSettle(now: TimeInterval) {
        _ = motion.tick(now: now)
        let frames = motion.settleFrames(from: now, interval: Self.renderServerFrameInterval)
        guard frames.count >= 2, let landed = frames.last else {
            UIView.performWithoutAnimation { writeTransform(dockletTransform()) }
            return
        }
        renderServerSettleGeneration += 1
        renderServerSettleClockStart = now
        let generation = renderServerSettleGeneration
        let duration = Double(frames.count - 1) * Self.renderServerFrameInterval

        CATransaction.begin()
        CATransaction.setCompletionBlock { [weak self] in
            guard let self, renderServerSettleGeneration == generation else { return }
            finishRenderServerSettle()
        }
        UIView.performWithoutAnimation { foldSurface.transform = dockletTransform(of: landed) }
        foldSurface.layer.add(poseAnimation(frames: frames, duration: duration), forKey: Self.renderServerSettleKey)
        outputs.glow(motion.edgeGlowRect(geometry: geometry), isKeyboardUp ? .fadeOut : .fadeIn(duration))
        outputs.grabZone(isKeyboardUp ? .zero : motion.grabZoneRect(geometry: geometry))
        CATransaction.commit()
    }

    func poseAnimation(frames: [DockletMotion], duration: TimeInterval) -> CAKeyframeAnimation {
        let animation = CAKeyframeAnimation(keyPath: "transform")
        animation.values = frames.map { frame in
            NSValue(caTransform3D: CATransform3DMakeAffineTransform(dockletTransform(of: frame)))
        }
        animation.calculationMode = .linear
        animation.duration = duration
        return animation
    }

    /// Lands a render-server settle that ran to its last frame. The spring is ticked over the same times as the
    /// frames were sampled, so it lands on the same pose.
    func finishRenderServerSettle() {
        guard let clockStart = renderServerSettleClockStart else { return }
        renderServerSettleClockStart = nil
        motion = motion.settleFrames(from: clockStart, interval: Self.renderServerFrameInterval).last ?? motion
        UIView.performWithoutAnimation { writeTransform(dockletTransform()) }
        settleLanded()
    }

    /// Stops a render-server settle where it is on screen, so the bar carries on from that pose. The spring is ticked
    /// to the time the animation had reached, and writing the pose sets the glow from it. A settle whose animation has
    /// already ended but whose completion has not yet run lands instead, so a catch in that gap does not read it as
    /// unstarted.
    func stopRenderServerSettle() {
        guard let clockStart = renderServerSettleClockStart else { return }
        guard foldSurface.layer.animation(forKey: Self.renderServerSettleKey) != nil else {
            finishRenderServerSettle()
            return
        }
        renderServerSettleClockStart = nil
        renderServerSettleGeneration += 1
        let wasSettling = motion.isSettling
        _ = motion.tick(now: clockStart + renderServerSettleElapsed())
        foldSurface.layer.removeAnimation(forKey: Self.renderServerSettleKey)
        UIView.performWithoutAnimation { writeTransform(dockletTransform()) }
        if wasSettling, !motion.isSettling {
            settleLanded()
        }
    }

    /// How long the pose animation has run on the render server. Zero until Core Animation has committed it.
    func renderServerSettleElapsed() -> TimeInterval {
        guard let beginTime = foldSurface.layer.animation(forKey: Self.renderServerSettleKey)?.beginTime,
              beginTime > 0 else {
            return 0
        }
        return max(0, CACurrentMediaTime() - beginTime)
    }

    func tickSettle(at time: CFTimeInterval) {
        assert(motion.contentFadeTarget == emittedContentFade)
        let wasSettling = motion.isSettling
        let haptic = motion.tick(now: time)
        writeTransform(dockletTransform())
        if let haptic {
            playHaptic(haptic)
        }
        if peek.isOver(at: CACurrentMediaTime()) {
            peek.stop()
        }
        if wasSettling, !motion.isSettling {
            settleLanded()
        }
        if !motion.isSettling, !peek.isPlaying {
            stopSettling()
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
    /// keyboard is up, neither is shown.
    func writeTransform(_ transform: CGAffineTransform) {
        foldSurface.transform = transform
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
    /// A tuck with no kind is not announced, so it shows no tip and arms no peek.
    func tuckQuietly(announcing kind: DockletTuckKind?) {
        userOverride = .tucked
        pendingTuckKind = kind
        commit(.tucked)
        cancelFoldAnimator()
        let now = CACurrentMediaTime()
        motion.quietSettle(to: .tucked, now: now, reduceMotion: isReduceMotionEnabled)
        syncContentFade()
        if isReduceMotionEnabled {
            startSettling()
        } else {
            startRenderServerSettle(now: now)
        }
        rescheduleAutoHide()
    }

    /// A settle has landed. A tuck that lands tucked is announced, and the session's first one arms the peek.
    func settleLanded() {
        if let kind = pendingTuckKind, state == .tucked {
            outputs.tuckLanded(kind)
            armPeek()
        }
        pendingTuckKind = nil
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

    func autoHideFired() {
        autoHideTask = nil
        syncAutoHideBlockers()
        guard autoHide.isDue(at: CACurrentMediaTime()) else {
            rescheduleAutoHide()
            return
        }
        tuckQuietly(announcing: .autoHide)
    }

    /// The drag, settle and state blockers, which change inside this controller.
    func syncAutoHideBlockers() {
        let now = CACurrentMediaTime()
        autoHide.setBlocked(.motionRunning, isDragging || motion.isSettling, at: now)
        autoHide.setBlocked(.notShown, state != .shown, at: now)
    }
}
