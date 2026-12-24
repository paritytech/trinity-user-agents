import MetalKit
import QuartzCore
import SwiftUI

/// Draws one prepared renderable on its family's queue, with its own clock and the shared motion input,
/// as the frame policy decides.
public struct GPUSurface: UIViewRepresentable {
    let renderable: GPURenderableProtocol
    let context: GPUContextProtocol
    let systemState: GPUSystemState
    let motionInput: MotionInputProtocol
    let isVisible: Bool
    /// Changing it asks for one redraw, for content the renderable changed in place.
    let contentRevision: Int
    let onStats: @MainActor (GPUFrameStats) -> Void
    let onPlain: @MainActor () -> Void

    /// `onPlain` is called once, when the surface goes over its GPU budget at the cheapest step and stops drawing.
    public init(
        renderable: GPURenderableProtocol,
        context: GPUContextProtocol,
        systemState: GPUSystemState,
        motionInput: MotionInputProtocol = MotionInput.shared,
        isVisible: Bool = true,
        contentRevision: Int = 0,
        onStats: @escaping @MainActor (GPUFrameStats) -> Void = { _ in },
        onPlain: @escaping @MainActor () -> Void = {}
    ) {
        self.renderable = renderable
        self.context = context
        self.systemState = systemState
        self.motionInput = motionInput
        self.isVisible = isVisible
        self.contentRevision = contentRevision
        self.onStats = onStats
        self.onPlain = onPlain
    }

    public func makeCoordinator() -> Coordinator {
        Coordinator(context: context, systemState: systemState, motionInput: motionInput)
    }

    public func makeUIView(context: Context) -> GPUSurfaceView {
        let view = GPUSurfaceView(frame: .zero, device: self.context.device)
        view.colorPixelFormat = .bgra8Unorm
        view.isOpaque = false
        view.clearColor = MTLClearColorMake(0, 0, 0, 0)
        view.framebufferOnly = true
        view.autoResizeDrawable = false
        view.delegate = context.coordinator
        view.onLayout = { [weak coordinator = context.coordinator] in coordinator?.resizeDrawable() }
        view.onWindowChange = { [weak coordinator = context.coordinator] in coordinator?.update(isInWindow: $0) }
        return view
    }

    public func updateUIView(_ view: GPUSurfaceView, context: Context) {
        let coordinator = context.coordinator
        coordinator.renderable = renderable
        coordinator.onStats = onStats
        coordinator.onPlain = onPlain
        coordinator.update(view: view, isVisible: isVisible)
        coordinator.update(contentRevision: contentRevision)
    }

    public static func dismantleUIView(_ view: GPUSurfaceView, coordinator: Coordinator) {
        view.isPaused = true
        view.delegate = nil
        view.onLayout = nil
        view.onWindowChange = nil
        coordinator.stop()
    }

    @MainActor
    public final class Coordinator: NSObject, MTKViewDelegate {
        var renderable: GPURenderableProtocol? {
            didSet {
                guard renderable !== oldValue, isInWindow else { return }
                oldValue?.surfaceDidChange(isInWindow: false)
                renderable?.surfaceDidChange(isInWindow: true)
            }
        }

        var onStats: (@MainActor (GPUFrameStats) -> Void)?
        var onPlain: (@MainActor () -> Void)?

        private static let windowFrames = 600
        private static let reportInterval: TimeInterval = 0.5

        private let context: GPUContextProtocol
        private let systemState: GPUSystemState
        private let motionInput: MotionInputProtocol
        private weak var view: MTKView?
        private var isVisible = true
        private var isInWindow = false
        private var decision = GPUFramePolicyInputs().decision
        private var hasReportedPlain = false
        private var systemStateToken: ObservationToken?
        private var clock = GPUSurfaceClock()
        private var motionToken: ObservationToken?
        private var latestMotion: MotionReading?
        private var recentMilliseconds: [Double] = []
        private var lastReport: CFTimeInterval = 0
        private var contentRevision = 0
        private var needsRedraw = true
        private var appliedBudgetLevel = GPUBudgetLevel.full

        init(context: GPUContextProtocol, systemState: GPUSystemState, motionInput: MotionInputProtocol) {
            self.context = context
            self.systemState = systemState
            self.motionInput = motionInput
            super.init()
            systemStateToken = systemState.observe { [weak self] in self?.apply() }
        }

        public func mtkView(_ view: MTKView, drawableSizeWillChange _: CGSize) {
            if view.isPaused { view.setNeedsDisplay() }
        }

        public func draw(in view: MTKView) {
            followBudgetLevel()
            guard
                decision.isRunning,
                let renderable,
                !isUnchangedSinceLastFrame(renderable, in: view),
                let drawable = view.currentDrawable,
                let commandBuffer = context.queue(for: renderable.family).makeCommandBuffer()
            else { return }

            let frameMilliseconds = 1_000 / Double(decision.framesPerSecond)
            renderable.encode(frame: nextFrame(), into: commandBuffer, target: drawable.texture)
            commandBuffer.addCompletedHandler { [weak self] finished in
                let milliseconds = (finished.gpuEndTime - finished.gpuStartTime) * 1_000
                Task { @MainActor in self?.record(milliseconds, frameMilliseconds: frameMilliseconds) }
            }
            commandBuffer.present(drawable)
            commandBuffer.commit()
            needsRedraw = false
        }
    }
}

/// An `MTKView` that reports layout, so the surface can size its drawable by the frame policy's resolution scale.
public final class GPUSurfaceView: MTKView {
    var onLayout: (() -> Void)?
    var onWindowChange: ((Bool) -> Void)?

    override public func layoutSubviews() {
        super.layoutSubviews()
        onLayout?()
    }

    override public func didMoveToWindow() {
        super.didMoveToWindow()
        onWindowChange?(window != nil)
    }
}

extension GPUSurface.Coordinator {
    func update(view: MTKView, isVisible: Bool) {
        self.view = view
        self.isVisible = isVisible
        apply()
    }

    func update(isInWindow: Bool) {
        guard self.isInWindow != isInWindow else { return }
        self.isInWindow = isInWindow
        if !isInWindow {
            view?.isPaused = true
            view?.releaseDrawables()
        }
        renderable?.surfaceDidChange(isInWindow: isInWindow)
        apply()
    }

    func resizeDrawable() {
        guard let view, !view.bounds.isEmpty else { return }
        let scale = view.traitCollection.displayScale * decision.resolutionScale
        let size = CGSize(width: (view.bounds.width * scale).rounded(), height: (view.bounds.height * scale).rounded())
        guard view.drawableSize != size else { return }
        view.drawableSize = size
        needsRedraw = true
        if view.enableSetNeedsDisplay { view.setNeedsDisplay() }
    }

    func update(contentRevision revision: Int) {
        guard revision != contentRevision else { return }
        contentRevision = revision
        needsRedraw = true
        guard let view, view.enableSetNeedsDisplay else { return }
        view.setNeedsDisplay()
    }

    func stop() {
        systemStateToken = nil
        motionToken = nil
        renderable = nil
    }
}

private extension GPUSurface.Coordinator {
    func apply() {
        guard let view, let renderable else { return }
        needsRedraw = true
        appliedBudgetLevel = renderable.budget.level
        let inputs = systemState.policyInputs(isVisible: isVisible && isInWindow, budgetLevel: appliedBudgetLevel)
        decision = inputs.decision
        if !decision.isRunning { clock.stop() }
        observesMotion(renderable.wantsMotion && decision.isRunning && decision.motionEnabled)
        view.preferredFramesPerSecond = decision.framesPerSecond
        resizeDrawable()

        let isStill = decision.timeFrozen || !renderable.wantsContinuousFrames
        view.enableSetNeedsDisplay = decision.isRunning && isStill
        view.isPaused = !decision.isRunning || isStill
        if view.enableSetNeedsDisplay { view.setNeedsDisplay() }

        if decision.goesPlain { reportPlainOnce() }
    }

    /// Applies a budget level this coordinator did not record itself, such as one another surface changed.
    func followBudgetLevel() {
        guard let renderable, renderable.budget.level != appliedBudgetLevel else { return }
        apply()
    }

    /// A frame whose inputs did not change would draw the same pixels, so a running surface skips it.
    func isUnchangedSinceLastFrame(_ renderable: GPURenderableProtocol, in view: MTKView) -> Bool {
        !view.isPaused && !renderable.wantsTime && !needsRedraw
    }

    func nextFrame() -> GPUFrame {
        let time = clock.frameTime(at: CACurrentMediaTime(), frozen: decision.timeFrozen)
        return GPUFrame(
            time: time,
            motion: decision.timeFrozen ? nil : latestMotion,
            timeFrozen: decision.timeFrozen
        )
    }

    func reportPlainOnce() {
        guard !hasReportedPlain else { return }
        hasReportedPlain = true
        onPlain?()
    }

    func observesMotion(_ isObserving: Bool) {
        guard isObserving else {
            motionToken = nil
            latestMotion = nil
            return
        }
        guard motionToken == nil else { return }
        motionToken = motionInput.observe { [weak self] reading in
            MainActor.assumeIsolated {
                self?.latestMotion = reading
                self?.needsRedraw = true
            }
        }
    }

    func record(_ milliseconds: Double, frameMilliseconds: Double) {
        let now = CACurrentMediaTime()
        renderable?.budget.record(
            gpuMilliseconds: milliseconds,
            frameMilliseconds: frameMilliseconds,
            at: now
        )
        followBudgetLevel()

        recentMilliseconds.append(milliseconds)
        if recentMilliseconds.count > Self.windowFrames {
            recentMilliseconds.removeFirst(recentMilliseconds.count - Self.windowFrames)
        }
        guard now - lastReport >= Self.reportInterval,
              let stats = GPUFrameStats(milliseconds: recentMilliseconds, decision: decision)
        else { return }
        lastReport = now
        onStats?(stats)
    }
}
