import CoreMotion

/// Where readings come from, so the motion input can be driven without a phone.
protocol MotionSensorProtocol: AnyObject {
    var isAvailable: Bool { get }

    /// Delivers readings on the main queue until `stop`.
    func start(interval: TimeInterval, handler: @escaping (MotionReading) -> Void)

    func stop()
}

/// Device motion from `CMMotionManager`, with no explicit reference frame.
final class CoreMotionSensor: MotionSensorProtocol {
    private let manager = CMMotionManager()

    var isAvailable: Bool {
        manager.isDeviceMotionAvailable
    }

    func start(interval: TimeInterval, handler: @escaping (MotionReading) -> Void) {
        manager.deviceMotionUpdateInterval = interval
        manager.startDeviceMotionUpdates(to: .main) { update, _ in
            guard let update else { return }

            handler(MotionReading(update))
        }
    }

    func stop() {
        manager.stopDeviceMotionUpdates()
    }
}
