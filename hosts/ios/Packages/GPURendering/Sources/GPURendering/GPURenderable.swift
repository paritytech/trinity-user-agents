import Metal

/// What a renderable draws one frame from.
public struct GPUFrame {
    /// Seconds since the surface came on screen.
    public let time: TimeInterval
    /// The newest motion reading, or nil before the first one arrives.
    public let motion: MotionReading?
}

/// Something a `GPUSurface` draws.
public protocol GPURenderableProtocol: AnyObject {
    var family: GPURendererFamily { get }

    /// When false, the surface draws once and pauses until its size changes.
    var wantsContinuousFrames: Bool { get }

    /// Whether it reads the device's tilt, orientation or rotation.
    var wantsMotion: Bool { get }

    func prepare(context: GPUContextProtocol) async throws

    func encode(frame: GPUFrame, into commandBuffer: MTLCommandBuffer, target: MTLTexture)
}

/// GPU milliseconds per frame over the recent frames.
public struct GPUFrameStats: Equatable, Sendable {
    public let frames: Int
    public let minimum: Double
    public let median: Double
    public let maximum: Double

    init?(milliseconds: [Double]) {
        let sorted = milliseconds.sorted()
        guard let minimum = sorted.first, let maximum = sorted.last else { return nil }
        frames = sorted.count
        self.minimum = minimum
        median = sorted[sorted.count / 2]
        self.maximum = maximum
    }
}
