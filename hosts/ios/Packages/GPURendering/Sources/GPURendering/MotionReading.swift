import CoreMotion

/// One reading from the phone's motion sensors: which way is down, and how the phone is turned.
public struct MotionReading: Sendable {
    /// Which way is down, in the phone's own frame.
    public let gravity: CMAcceleration

    public let rotationMatrix: CMRotationMatrix
}

extension MotionReading {
    init(_ motion: CMDeviceMotion) {
        self.init(
            gravity: motion.gravity,
            rotationMatrix: motion.attitude.rotationMatrix
        )
    }
}
