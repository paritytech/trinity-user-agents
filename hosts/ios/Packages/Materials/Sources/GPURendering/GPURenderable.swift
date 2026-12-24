import Metal

/// What a renderable draws one frame from.
public struct GPUFrame {
    /// Seconds since the surface came on screen.
    public let time: TimeInterval
    /// The newest motion reading, or nil before the first one arrives.
    public let motion: MotionReading?
    /// Reduce Motion is on: time reads 0 and motion is nil.
    public let timeFrozen: Bool
}

/// Something a `GPUSurface` draws.
public protocol GPURenderableProtocol: AnyObject {
    var family: GPURendererFamily { get }

    /// Whether it reads the surface's time, so every frame differs.
    var wantsTime: Bool { get }

    /// Whether it reads the device's tilt, orientation or rotation.
    var wantsMotion: Bool { get }

    /// The GPU budget its frames are measured against. It outlives any one surface, so a surface mounted again
    /// resumes at the level it reached.
    var budget: GPUBudgetTracker { get set }

    func prepare(context: GPUContextProtocol) async throws

    func encode(frame: GPUFrame, into commandBuffer: MTLCommandBuffer, target: MTLTexture)

    /// Called when the surface showing it enters or leaves a window. Out of a window nothing is drawn, so it may
    /// free what it can rebuild.
    func surfaceDidChange(isInWindow: Bool)
}

extension GPURenderableProtocol {
    /// When false, the surface draws once and pauses until its size changes.
    var wantsContinuousFrames: Bool { wantsTime || wantsMotion }

    public func surfaceDidChange(isInWindow _: Bool) {}
}

/// GPU milliseconds per frame over the recent frames, and the frame rate cap and resolution scale drawn at.
public struct GPUFrameStats: Equatable, Sendable {
    public let frames: Int
    public let minimum: Double
    public let median: Double
    public let maximum: Double
    public let framesPerSecond: Int
    public let resolutionScale: Double

    init?(milliseconds: [Double], decision: GPUFrameDecision) {
        let sorted = milliseconds.sorted()
        guard let minimum = sorted.first, let maximum = sorted.last else { return nil }
        frames = sorted.count
        self.minimum = minimum
        median = sorted[sorted.count / 2]
        self.maximum = maximum
        framesPerSecond = decision.framesPerSecond
        resolutionScale = decision.resolutionScale
    }
}
