import GPURendering
import MetalKit
import PolkadotUI
import SwiftUI

/// Every holding, as real coins, in one of two arrangements.
///
/// Collapsed, they are the summary strip: a fixed height however many there are, face on with
/// margins while they fit, turning about their vertical axis as they multiply, thinning once fully
/// edge-on. Expanded, the same coins spread into a honeycomb, one cell each however many there
/// are, and the card grows and scrolls. In either, one coin can be picked out into a band across
/// the top, large enough to read, with the rest faded back under it.
///
/// One view, one set of coins. A toggle only moves targets, so the coins fly between the two
/// arrangements rather than one view cutting to another.
///
/// The coins answer to a tap and to a flick up or down; what either means is the card's decision,
/// which is why both are reported rather than acted on.
struct CoinageCoinsView: UIViewRepresentable {
    enum Swipe: Equatable {
        case downward
    }

    /// Coins arrive in display order, Clearing first: both arrangements block on runs of one
    /// partition, so ordering them is the presenter's job, not this view's.
    /// What the coins came out as, so the card can grow with them and label the blocks.
    struct Metrics: Equatable {
        var height: CGFloat = CoinageStripLayout.Options().height
        var blocks: [Block] = []
        /// How far each partition's run reaches, so the card can rule and label it.
        var runs: [CoinageStripLayout.Span] = []
        /// Where the band's top is while a coin is picked, for the trace beside it.
        var focusTop: CGFloat?
        /// Whether any coin is still on its way. The card must not resize the drawing surface
        /// while one is: a Metal layer resized mid-flight shows a frame of its old texture mapped
        /// into the new bounds, and the field re-aimed under it pauses the coins for the stagger.
        var isMoving = false

        struct Block: Equatable, Identifiable {
            let partition: CoinageStripLayout.Partition
            let top: CGFloat

            var id: String { partition.rawValue }
        }
    }

    let coins: [CoinageScene.Coin]
    let isExpanded: Bool
    var focus: CoinageArrangement.Focus?
    /// The studio held where a hand would otherwise turn it, and every coin leaned the same way,
    /// from the debug dials. Nil follows the phone, which is how the coins ship.
    var fixedLight: CoinageTilt.Turn?
    var fixedLean: CoinageTilt.Turn?
    var coinSet: CoinageScene.CoinSet = .shipped
    @Binding var metrics: Metrics
    var stripHeight: CGFloat = CoinageStripLayout.Options().height
    /// The coin under a tap, or `nil` for a tap on empty ground.
    var onTap: (String?) -> Void = { _ in }
    var onSwipe: (Swipe) -> Void = { _ in }
    /// Each defaults to the one instance it is meant to have, because the view model
    /// this view is built from is state and callbacks and threading a renderer, a sensor and the system state
    /// through it would put more in the wrong place than it took out. A test passes its own.
    var loader: CoinageRendererLoading = CoinageRendererLoader.shared
    var motion: MotionInputProtocol = MotionInput.shared
    var systemState: GPUSystemState = .shared

    func makeCoordinator() -> Coordinator {
        Coordinator(
            coins: coins,
            isExpanded: isExpanded,
            focus: focus,
            stripHeight: stripHeight,
            loader: loader,
            motion: motion,
            systemState: systemState
        ) { measured in
            metrics = measured
        }
    }

    func makeUIView(context: Context) -> CoinageFieldView {
        let view = CoinageMetalView(frame: .zero, device: context.coordinator.device)
        view.colorPixelFormat = .bgra8Unorm
        view.depthStencilPixelFormat = .depth32Float
        view.clearColor = MTLClearColor(red: 0, green: 0, blue: 0, alpha: 0)
        view.clearDepth = 1
        view.isOpaque = false
        view.layer.isOpaque = false
        view.backgroundColor = .clear
        // Expanding gives the view its full height in one step, and until the next frame is drawn
        // the layer still holds the strip's much shorter texture. Under the default gravity that
        // texture is stretched to fill, which is a flash of coins smeared down the card. Anchored
        // top left it is simply drawn where it already was, at its own size, and the grid replaces
        // it on the next frame.
        view.layer.contentsGravity = .topLeft
        // The display's own rate, 120 on a ProMotion phone: every stage between the wrist and the
        // pixel quantises to a frame, and the light is meant to feel attached to the hand.
        view.preferredFramesPerSecond = UIScreen.main.maximumFramesPerSecond
        // Driven by the display link, paused the moment the springs settle, so coins at rest cost
        // nothing. `enableSetNeedsDisplay` would switch the link off and leave the view drawing one
        // frame per change, which renders correctly and never animates.
        view.enableSetNeedsDisplay = false
        view.isPaused = true

        // Whatever the pipeline was built for. Asking the device again here could answer
        // differently, and a pipeline and a render pass that disagree on samples fail validation at
        // the draw call rather than anywhere that would explain it.
        view.sampleCount = context.coordinator.sampleCount

        view.delegate = context.coordinator
        context.coordinator.attach(to: view)

        let field = CoinageFieldView(surface: view)
        field.onWindow = { [weak coordinator = context.coordinator] window, clearTop, clearHeight in
            coordinator?.clear = (clearTop, clearHeight)
            coordinator?.window = window
        }
        field.onVisibility = { [weak coordinator = context.coordinator] visible in
            coordinator?.visibilityChanged(visible)
        }
        field.onWindowPresence = { [weak coordinator = context.coordinator] inWindow in
            coordinator?.windowPresenceChanged(inWindow)
        }

        return field
    }

    func updateUIView(_: CoinageFieldView, context: Context) {
        context.coordinator.onTap = onTap
        context.coordinator.onSwipe = onSwipe
        context.coordinator.coinSet = coinSet
        context.coordinator.fixedLight = fixedLight
        context.coordinator.fixedLean = fixedLean
        context.coordinator.update(coins: coins, isExpanded: isExpanded, focus: focus)
    }

    static func dismantleUIView(_: CoinageFieldView, coordinator: Coordinator) {
        coordinator.detach()
    }
}

// MARK: - Coordinator

extension CoinageCoinsView {
    /// Owns the renderer, which owns the meshes and the studio, and the field, which owns where
    /// every coin has got to. It outlives both arrangements, which is what lets coins fly between
    /// them instead of being made afresh.
    final class Coordinator: NSObject, MTKViewDelegate {
        /// The device and its sample count are needed the moment the view is made; the renderer is
        /// not, because a view with nothing to draw simply draws nothing.
        let device = GPUContext.shared?.device
        let sampleCount: Int

        var onTap: (String?) -> Void = { _ in }
        var onSwipe: (Swipe) -> Void = { _ in }

        /// Which coins the denominations are drawn as. A change is a relayout: the outlines
        /// decide how wide the strip is.
        var coinSet: CoinageScene.CoinSet = .shipped {
            didSet {
                guard coinSet != oldValue else { return }

                laidOut = .zero
                run()
            }
        }

        var fixedLight: CoinageTilt.Turn? { didSet { if fixedLight != oldValue { run() } } }
        var fixedLean: CoinageTilt.Turn? { didSet { if fixedLean != oldValue { run() } } }

        var window: CGFloat = 0 {
            didSet { if window != oldValue { run() } }
        }

        /// The part of the field on screen and clear of the bars, as a top and a height, for
        /// placing the band where it can be read.
        var clear: (top: CGFloat, height: CGFloat) = (0, .infinity) {
            didSet { if clear != oldValue { follow() } }
        }

        /// How tall the coins alone are as last laid out, for placing the band under or over them.
        private var coinsHeight: CGFloat = 0

        private var renderer: CoinageMetalRenderer?
        private let field = CoinageCoinField()
        private let tilt: CoinageTilt
        private let report: (Metrics) -> Void
        private let stripHeight: CGFloat
        private var coins: [CoinageScene.Coin]
        private var isExpanded: Bool
        private var focus: CoinageArrangement.Focus?
        private var laidOut: CGSize = .zero
        private var lastFrame: CFTimeInterval?
        private var reported = Metrics()
        private weak var view: MTKView?
        private var isVisible = false
        private var isAppActive = false
        private var decision = GPUFramePolicyInputs(isVisible: false).decision
        private let systemState: GPUSystemState
        private let loader: CoinageRendererLoading
        /// Off out of a window and once detached, so a renderer that arrives then is dropped.
        private var wantsRenderer = true
        private var systemStateToken: ObservationToken?

        init(
            coins: [CoinageScene.Coin],
            isExpanded: Bool,
            focus: CoinageArrangement.Focus?,
            stripHeight: CGFloat,
            loader: CoinageRendererLoading,
            motion: MotionInputProtocol,
            systemState: GPUSystemState,
            report: @escaping (Metrics) -> Void
        ) {
            self.coins = coins
            self.isExpanded = isExpanded
            self.focus = focus
            self.stripHeight = stripHeight
            self.report = report
            self.systemState = systemState
            self.loader = loader
            tilt = CoinageTilt(motion: motion)
            sampleCount = loader.sampleCount(for: device)
            super.init()

            loadRenderer()
        }

        func attach(to view: CoinageMetalView) {
            self.view = view
            view.listensForSwipes = !isExpanded
            view.onTap = { [weak self] point in self?.tapped(at: point) }
            view.onSwipe = { [weak self] swipe in self?.onSwipe(swipe) }
            systemStateToken = MainActor.assumeIsolated {
                systemState.observe { [weak self] in self?.applyPolicy() }
            }
            applyPolicy()
        }

        func detach() {
            tilt.stop()
            systemStateToken = nil
            view = nil
            wantsRenderer = false
            renderer = nil
        }

        func visibilityChanged(_ visible: Bool) {
            isVisible = visible
            applyPolicy()
        }

        /// A tab switch keeps the view alive out of the window, so the renderer and the drawables
        /// are given back here rather than when the view is dismantled.
        func windowPresenceChanged(_ inWindow: Bool) {
            wantsRenderer = inWindow && view != nil

            guard wantsRenderer else {
                view?.isPaused = true
                view?.releaseDrawables()
                renderer = nil
                endMovementReport()
                return
            }

            if renderer == nil { loadRenderer() }
        }

        func update(coins: [CoinageScene.Coin], isExpanded: Bool, focus: CoinageArrangement.Focus?) {
            guard coins != self.coins || isExpanded != self.isExpanded || focus != self.focus else { return }

            self.coins = coins
            self.isExpanded = isExpanded
            self.focus = focus
            (view as? CoinageMetalView)?.listensForSwipes = !isExpanded
            laidOut = .zero
            run()
        }

        /// Only wakes the view. Whether the coins need re-aiming is the draw's decision, and it
        /// asks only about the width: both arrangements are laid out against the width alone, and
        /// the card changes the height on its own account, giving the surface back once the coins
        /// have settled. Re-aiming on a height change restarted every coin's stagger, which read
        /// as a hitch just before they arrived.
        func mtkView(_: MTKView, drawableSizeWillChange _: CGSize) {
            run()
        }

        func draw(in view: MTKView) {
            // iOS refuses GPU work in the background, and layout can draw synchronously then.
            guard isAppActive else { return }
            // Nothing to draw with yet. The loader wakes the view when there is.
            guard let renderer else {
                view.isPaused = true
                return
            }

            let size = view.bounds.size

            guard size.width > 0 else { return }

            if abs(size.width - laidOut.width) > 0.5 {
                retarget(width: size.width, designs: renderer.store.designs)
                laidOut = size
            }

            let moved = advance()

            let batches = CoinageScene.batches(
                for: field,
                designs: renderer.store.designs,
                window: window,
                set: coinSet
            )

            renderer.draw(
                batches,
                in: view,
                viewport: Self.viewport(of: view),
                dpr: view.contentScaleFactor,
                light: fixedLight ?? (decision.motionEnabled ? tilt.turn : .zero),
                lean: fixedLean ?? .zero,
                coinSet: coinSet,
                withinTransaction: (view as? CoinageMetalView)?.isDrawingWithinTransaction == true
            )

            if !field.isMoving {
                endMovementReport()
            }

            if !field.isMoving, !moved {
                view.isPaused = true
                lastFrame = nil
            }
        }

        /// The size of the texture actually being drawn into, in points. The bounds can run ahead
        /// of the drawable by a frame while the view is resized, and a frame projected for one
        /// size into a texture of another is a frame of coins stretched.
        private static func viewport(of view: MTKView) -> CGSize {
            let drawable = view.drawableSize
            let scale = max(view.contentScaleFactor, 1)

            guard drawable.width > 0, drawable.height > 0 else { return view.bounds.size }

            return CGSize(width: drawable.width / scale, height: drawable.height / scale)
        }
    }
}

// MARK: - Driving

private extension CoinageCoinsView.Coordinator {
    func loadRenderer() {
        loader.load { [weak self] renderer in
            guard let self, wantsRenderer else { return }
            // Callers queued during one build are all delivered together, so the first holds it.
            guard self.renderer == nil else { return }

            self.renderer = renderer
            // Whatever the field was told while there was nothing to draw it with.
            laidOut = .zero
            run()
        }
    }

    /// The card holds the surface still while coins move, so it is told once when they stop or stop being drawn.
    func endMovementReport() {
        guard reported.isMoving else { return }

        reported.isMoving = false
        report(reported)
    }

    /// Wakes the view unless the frame policy has it paused. Everything else is the springs' business.
    func run() {
        lastFrame = nil
        guard decision.isRunning else { return }

        view?.isPaused = false
    }

    /// Asks the frame policy whether this field draws now, and applies the answer to the tilt and the view.
    func applyPolicy() {
        let inputs = MainActor.assumeIsolated {
            systemState.policyInputs(isVisible: isVisible)
        }
        isAppActive = inputs.isAppActive
        decision = inputs.decision

        if decision.isRunning, decision.motionEnabled {
            startTilt()
        } else {
            tilt.stop()
        }

        if decision.isRunning {
            run()
        } else {
            view?.isPaused = true
        }
    }

    /// The studio turns with the phone even when nothing else is moving, and the view sleeps
    /// whenever nothing is moving, so motion has to wake it rather than be waited for.
    func startTilt() {
        tilt.onMove = { [weak self] in self?.run() }
        tilt.start()
    }

    /// Keeps the picked coin and its band at the bottom of the screen as the page scrolls: the
    /// coin is re-aimed, springs and all, and the card is told where the band now is.
    func follow() {
        guard var focus, field.members.contains(where: { $0.coin.id == focus.id }) else { return }

        focus.window = clear.top
        focus.viewport = clear.height

        let top = CoinageArrangement.bandTop(for: focus, coinsHeight: coinsHeight)

        guard top != reported.focusTop else { return }

        field.move(focus.id, to: CoinageArrangement.pickedCentre(bandTop: top))
        reported.focusTop = top
        reported.height = max(coinsHeight, top + max(focus.band, CoinageArrangement.focusBandMinimum))
        reported.isMoving = true
        report(reported)
        run()
    }

    /// Against where the coins are now, which mid-flight is where the finger sees them.
    func tapped(at point: CGPoint) {
        onTap(CoinageScene.coin(at: CGPoint(x: point.x, y: point.y + window), in: field))
    }

    /// A real elapsed time rather than a nominal frame: the spring is exact for any step, and a
    /// dropped frame should not slow the motion down.
    /// Returns whether the studio is still turning, so a field at rest keeps drawing only while
    /// the phone is actually being moved.
    func advance() -> Bool {
        let now = CACurrentMediaTime()
        let elapsed = lastFrame.map { min(now - $0, 1.0 / 20) } ?? 1.0 / 60
        lastFrame = now

        field.advance(by: CGFloat(elapsed))

        return tilt.advance(by: CGFloat(elapsed))
    }

    /// The height the grid is packed against, which is what makes the coins shrink at all.
    ///
    /// It has to be a real height or nothing ever fails to fit: the grid would keep the largest
    /// coins whatever the count, and five hundred holdings would lay out about five thousand points
    /// tall. Past sixteen thousand device pixels the drawable is clamped and scaled, which is what
    /// turned the five hundred coin grid into a blur.
    ///
    /// A screenful, because the grid is meant to be taken in at a glance. Overflowing it costs a
    /// scroll rather than a redraw: the coins are already at their smallest by then.
    var gridBudget: CGFloat {
        let screen = view?.window?.windowScene?.screen.bounds.height ?? 800

        return max(screen * 0.62, 240)
    }

    func retarget(width: CGFloat, designs: [CoinageAssetStore.Design]) {
        // The band is placed against what is on screen as the coin is picked, and stays there.
        var anchored = focus
        anchored?.window = clear.top
        anchored?.viewport = clear.height

        let result = CoinageArrangement.targets(
            for: coins,
            arrangement: isExpanded ? .grid : .strip,
            focus: anchored,
            area: CGSize(width: width, height: gridBudget),
            designs: designs,
            stripHeight: stripHeight,
            set: coinSet
        )

        field.retarget(
            result.targets,
            spawningFrom: width,
            // Spreading out, the last coins have furthest to travel; gathering back in, the first
            // ones do. Either way the long haul sets off first.
            stagger: isExpanded ? .fromBack : .fromFront
        )
        reported = CoinageCoinsView.Metrics(
            height: result.height,
            blocks: result.blocks.map {
                CoinageCoinsView.Metrics.Block(partition: $0.partition, top: $0.top)
            },
            runs: result.runs,
            focusTop: result.focusTop,
            isMoving: true
        )
        coinsHeight = result.coinsHeight
        report(reported)
        run()
    }
}
