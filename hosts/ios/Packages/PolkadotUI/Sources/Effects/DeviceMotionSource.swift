import CoreMotion
import Foundation
import GPURendering

/// Where gravity comes from, so it can be stubbed for something that has none.
public protocol DeviceMotionObservable: AnyObject, Sendable {
    /// How often readings arrive, for an observer that integrates between them.
    var updateInterval: TimeInterval { get }

    /// Starts the sensor if nobody was watching, and keeps it running until the returned token
    /// goes away. Readings arrive on the main queue.
    func observe(_ receive: @escaping (CMAcceleration) -> Void) -> DeviceMotionToken
}

/// Holds a subscription open. Releasing it releases the sensor.
public final class DeviceMotionToken {
    private let subscription: ObservationToken

    init(subscription: ObservationToken) {
        self.subscription = subscription
    }
}

/// Gravity from the app's shared motion input, for everything that reacts to how the phone is held.
///
/// Raw gravity rather than anything derived, because its two readers want different things from
/// it: the card effects normalize it against a reference captured after a warmup, and the coins
/// turn their studio by it. Both would rather have the reading than each other's interpretation
/// of it.
public final class DeviceMotionSource: DeviceMotionObservable, @unchecked Sendable {
    public static let shared = DeviceMotionSource(motion: MotionInput.shared)

    private let motion: MotionInput

    init(motion: MotionInput) {
        self.motion = motion
    }

    public var updateInterval: TimeInterval {
        motion.updateInterval
    }

    public func observe(_ receive: @escaping (CMAcceleration) -> Void) -> DeviceMotionToken {
        DeviceMotionToken(subscription: motion.observe { receive($0.gravity) })
    }
}
