import CoreMotion

/// One reading from the phone's motion sensors: which way is down, and how the phone is turned.
public struct MotionReading: Sendable {
    /// Which way is down, in the phone's own frame.
    public let gravity: CMAcceleration

    /// Attitude in degrees, against the default reference frame.
    public let yaw: Double
    public let pitch: Double
    public let roll: Double
    public let rotationMatrix: CMRotationMatrix

    init(
        gravity: CMAcceleration,
        yaw: Double,
        pitch: Double,
        roll: Double,
        rotationMatrix: CMRotationMatrix
    ) {
        self.gravity = gravity
        self.yaw = yaw
        self.pitch = pitch
        self.roll = roll
        self.rotationMatrix = rotationMatrix
    }
}

extension MotionReading {
    init(_ motion: CMDeviceMotion) {
        self.init(
            gravity: motion.gravity,
            yaw: degrees(motion.attitude.yaw),
            pitch: degrees(motion.attitude.pitch),
            roll: degrees(motion.attitude.roll),
            rotationMatrix: motion.attitude.rotationMatrix
        )
    }
}

private func degrees(_ radians: Double) -> Double {
    radians * 180 / .pi
}
