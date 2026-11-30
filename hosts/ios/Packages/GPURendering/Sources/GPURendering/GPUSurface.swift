import MetalKit
import QuartzCore
import SwiftUI

/// Draws one prepared renderable on its family's queue, with its own clock and the shared motion input.
public struct GPUSurface: UIViewRepresentable {
    let renderable: GPURenderableProtocol
    let context: GPUContextProtocol
    let onStats: @MainActor (GPUFrameStats) -> Void

    public init(
        renderable: GPURenderableProtocol,
        context: GPUContextProtocol,
        onStats: @escaping @MainActor (GPUFrameStats) -> Void = { _ in }
    ) {
        self.renderable = renderable
        self.context = context
        self.onStats = onStats
    }

    public func makeCoordinator() -> Coordinator {
        Coordinator(context: context)
    }

    public func makeUIView(context: Context) -> MTKView {
        let view = MTKView(frame: .zero, device: self.context.device)
        view.colorPixelFormat = .bgra8Unorm
        view.isOpaque = false
        view.clearColor = MTLClearColorMake(0, 0, 0, 0)
        view.framebufferOnly = true
        view.preferredFramesPerSecond = 60
        view.delegate = context.coordinator
        return view
    }

    public func updateUIView(_ view: MTKView, context: Context) {
        context.coordinator.renderable = renderable
        context.coordinator.onStats = onStats
        context.coordinator.observesMotion(renderable.wantsMotion)
        let isStill = !renderable.wantsContinuousFrames
        view.enableSetNeedsDisplay = isStill
        view.isPaused = isStill
        if isStill { view.setNeedsDisplay() }
    }

    public static func dismantleUIView(_ view: MTKView, coordinator: Coordinator) {
        view.isPaused = true
        view.delegate = nil
        coordinator.stop()
    }

    @MainActor
    public final class Coordinator: NSObject, MTKViewDelegate {
        var renderable: GPURenderableProtocol?
        var onStats: (@MainActor (GPUFrameStats) -> Void)?

        private static let windowFrames = 600
        private static let reportInterval: TimeInterval = 0.5

        private let context: GPUContextProtocol
        private var startedAt: CFTimeInterval?
        private var motionToken: MotionToken?
        private var latestMotion: MotionReading?
        private var recentMilliseconds: [Double] = []
        private var lastReport: CFTimeInterval = 0

        init(context: GPUContextProtocol) {
            self.context = context
        }

        public func mtkView(_ view: MTKView, drawableSizeWillChange _: CGSize) {
            if view.isPaused { view.setNeedsDisplay() }
        }

        public func draw(in view: MTKView) {
            guard
                let renderable,
                let drawable = view.currentDrawable,
                let commandBuffer = context.queue(for: renderable.family).makeCommandBuffer()
            else { return }

            let now = CACurrentMediaTime()
            let startedAt = startedAt ?? now
            self.startedAt = startedAt
            let frame = GPUFrame(time: now - startedAt, motion: latestMotion)

            renderable.encode(frame: frame, into: commandBuffer, target: drawable.texture)
            commandBuffer.addCompletedHandler { [weak self] finished in
                let milliseconds = (finished.gpuEndTime - finished.gpuStartTime) * 1_000
                Task { @MainActor in self?.record(milliseconds) }
            }
            commandBuffer.present(drawable)
            commandBuffer.commit()
        }
    }
}

extension GPUSurface.Coordinator {
    func observesMotion(_ wantsMotion: Bool) {
        guard wantsMotion else {
            motionToken = nil
            return
        }
        guard motionToken == nil else { return }
        motionToken = MotionInput.shared.observe { [weak self] reading in
            MainActor.assumeIsolated { self?.latestMotion = reading }
        }
    }

    func stop() {
        motionToken = nil
        renderable = nil
    }
}

private extension GPUSurface.Coordinator {
    func record(_ milliseconds: Double) {
        recentMilliseconds.append(milliseconds)
        if recentMilliseconds.count > Self.windowFrames {
            recentMilliseconds.removeFirst(recentMilliseconds.count - Self.windowFrames)
        }
        let now = CACurrentMediaTime()
        guard now - lastReport >= Self.reportInterval, let stats = GPUFrameStats(milliseconds: recentMilliseconds)
        else { return }
        lastReport = now
        onStats?(stats)
    }
}
