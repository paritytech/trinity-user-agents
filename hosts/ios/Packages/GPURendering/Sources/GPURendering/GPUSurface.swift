import MetalKit
import QuartzCore
import SwiftUI

/// Draws one prepared renderable on its family's queue, with its own clock and the shared motion input,
/// as the frame policy decides.
public struct GPUSurface: UIViewRepresentable {
    let renderable: GPURenderableProtocol
    let context: GPUContextProtocol
    let isVisible: Bool
    let onStats: @MainActor (GPUFrameStats) -> Void
    let onPlain: @MainActor () -> Void

    /// `onPlain` is called once, when the surface goes over its GPU budget at the cheapest step and stops drawing.
    public init(
        renderable: GPURenderableProtocol,
        context: GPUContextProtocol,
        isVisible: Bool = true,
        onStats: @escaping @MainActor (GPUFrameStats) -> Void = { _ in },
        onPlain: @escaping @MainActor () -> Void = {}
    ) {
        self.renderable = renderable
        self.context = context
        self.isVisible = isVisible
        self.onStats = onStats
        self.onPlain = onPlain
    }

    public func makeCoordinator() -> Coordinator {
        Coordinator(context: context)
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
        return view
    }

    public func updateUIView(_ view: GPUSurfaceView, context: Context) {
        let coordinator = context.coordinator
        coordinator.renderable = renderable
        coordinator.onStats = onStats
        coordinator.onPlain = onPlain
        coordinator.update(view: view, isVisible: isVisible)
    }

    public static func dismantleUIView(_ view: GPUSurfaceView, coordinator: Coordinator) {
        view.isPaused = true
        view.delegate = nil
        view.onLayout = nil
        coordinator.stop()
    }

    @MainActor
    public final class Coordinator: NSObject, MTKViewDelegate {
        var renderable: GPURenderableProtocol?
        var onStats: (@MainActor (GPUFrameStats) -> Void)?
        var onPlain: (@MainActor () -> Void)?

        private static let windowFrames = 600
        private static let reportInterval: TimeInterval = 0.5

        private let context: GPUContextProtocol
        private weak var view: MTKView?
        private var inputs = GPUFramePolicyInputs()
        private var budget = GPUBudgetTracker()
        private var decision = GPUFramePolicy.decision(for: GPUFramePolicyInputs())
        private var hasReportedPlain = false
        private var systemObservers: [NSObjectProtocol] = []
        private var startedAt: CFTimeInterval?
        private var motionToken: MotionToken?
        private var latestMotion: MotionReading?
        private var recentMilliseconds: [Double] = []
        private var lastReport: CFTimeInterval = 0

        init(context: GPUContextProtocol) {
            self.context = context
            super.init()
            readSystemState()
            observeSystemState()
        }

        public func mtkView(_ view: MTKView, drawableSizeWillChange _: CGSize) {
            if view.isPaused { view.setNeedsDisplay() }
        }

        public func draw(in view: MTKView) {
            guard
                decision.isRunning,
                let renderable,
                let drawable = view.currentDrawable,
                let commandBuffer = context.queue(for: renderable.family).makeCommandBuffer()
            else { return }

            renderable.encode(frame: nextFrame(), into: commandBuffer, target: drawable.texture)
            commandBuffer.addCompletedHandler { [weak self] finished in
                let milliseconds = (finished.gpuEndTime - finished.gpuStartTime) * 1_000
                Task { @MainActor in self?.record(milliseconds) }
            }
            commandBuffer.present(drawable)
            commandBuffer.commit()
        }
    }
}

/// An `MTKView` that reports layout, so the surface can size its drawable by the frame policy's resolution scale.
public final class GPUSurfaceView: MTKView {
    var onLayout: (() -> Void)?

    override public func layoutSubviews() {
        super.layoutSubviews()
        onLayout?()
    }
}

extension GPUSurface.Coordinator {
    func update(view: MTKView, isVisible: Bool) {
        self.view = view
        inputs.isVisible = isVisible
        apply()
    }

    func resizeDrawable() {
        guard let view, !view.bounds.isEmpty else { return }
        let scale = view.traitCollection.displayScale * decision.resolutionScale
        let size = CGSize(width: (view.bounds.width * scale).rounded(), height: (view.bounds.height * scale).rounded())
        guard view.drawableSize != size else { return }
        view.drawableSize = size
        if view.enableSetNeedsDisplay { view.setNeedsDisplay() }
    }

    func stop() {
        systemObservers.forEach { NotificationCenter.default.removeObserver($0) }
        systemObservers = []
        motionToken = nil
        renderable = nil
    }
}

private extension GPUSurface.Coordinator {
    func apply() {
        guard let view, let renderable else { return }
        decision = GPUFramePolicy.decision(for: inputs)
        observesMotion(renderable.wantsMotion && decision.motionEnabled)
        view.preferredFramesPerSecond = decision.framesPerSecond
        resizeDrawable()

        let isStill = decision.timeFrozen || !renderable.wantsContinuousFrames
        view.enableSetNeedsDisplay = decision.isRunning && isStill
        view.isPaused = !decision.isRunning || isStill
        if view.enableSetNeedsDisplay { view.setNeedsDisplay() }

        if decision.goesPlain { reportPlainOnce() }
    }

    func nextFrame() -> GPUFrame {
        guard !decision.timeFrozen else { return GPUFrame(time: 0, motion: nil) }
        let now = CACurrentMediaTime()
        let startedAt = startedAt ?? now
        self.startedAt = startedAt
        return GPUFrame(time: now - startedAt, motion: latestMotion)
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
        motionToken = MotionInput.shared.observe { [weak self] reading in
            MainActor.assumeIsolated { self?.latestMotion = reading }
        }
    }

    func readSystemState() {
        inputs.isAppActive = UIApplication.shared.applicationState == .active
        inputs.reduceMotion = UIAccessibility.isReduceMotionEnabled
        inputs.lowPower = ProcessInfo.processInfo.isLowPowerModeEnabled
        inputs.thermalState = ProcessInfo.processInfo.thermalState
    }

    func observeSystemState() {
        observe(UIApplication.didBecomeActiveNotification) { $0.inputs.isAppActive = true }
        // The application state still reads active while this is delivered.
        observe(UIApplication.willResignActiveNotification) { $0.inputs.isAppActive = false }
        observe(UIAccessibility.reduceMotionStatusDidChangeNotification) {
            $0.inputs.reduceMotion = UIAccessibility.isReduceMotionEnabled
        }
        observe(.NSProcessInfoPowerStateDidChange) {
            $0.inputs.lowPower = ProcessInfo.processInfo.isLowPowerModeEnabled
        }
        observe(ProcessInfo.thermalStateDidChangeNotification) {
            $0.inputs.thermalState = ProcessInfo.processInfo.thermalState
        }
    }

    func observe(_ name: Notification.Name, update: @escaping @MainActor (GPUSurface.Coordinator) -> Void) {
        let center = NotificationCenter.default
        let observer = center.addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self else { return }
                update(self)
                self.apply()
            }
        }
        systemObservers.append(observer)
    }

    func record(_ milliseconds: Double) {
        let now = CACurrentMediaTime()
        if budget.record(gpuMilliseconds: milliseconds, at: now) {
            inputs.budgetLevel = budget.level
            apply()
        }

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
