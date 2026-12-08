import Foundation
import os

public protocol MotionInputProtocol: AnyObject, Sendable {
    /// How often readings arrive, for a reader that integrates between them.
    var updateInterval: TimeInterval { get }

    /// Starts the sensor if nobody was watching, and keeps it running until the returned token
    /// goes away. Readings arrive on the main queue.
    func observe(_ receive: @escaping @Sendable (MotionReading) -> Void) -> ObservationToken
}

/// The app's one motion input. It owns the single `CMMotionManager`, and every reader gets the same
/// readings, so the sensor pipeline runs once however many readers are on screen.
///
/// Reference counted: the sensor runs while something is watching, and stops when the last token
/// goes away. Nobody's subscription changes what anybody else receives.
public final class MotionInput: MotionInputProtocol, @unchecked Sendable {
    public static let shared = MotionInput(sensor: CoreMotionSensor())

    /// Fast enough for a specular highlight to track a wrist and for the card shine to feel attached
    /// to the phone. Readers smooth their own way on top of it.
    public let updateInterval: TimeInterval = 1.0 / 40

    private let sensor: MotionSensorProtocol
    private let observers = OSAllocatedUnfairLock(initialState: [UUID: @Sendable (MotionReading) -> Void]())

    init(sensor: MotionSensorProtocol) {
        self.sensor = sensor
    }

    /// Starts the sensor if nobody was watching. Readings arrive on the main queue.
    public func observe(_ receive: @escaping @Sendable (MotionReading) -> Void) -> ObservationToken {
        let id = UUID()
        let isFirst = observers.withLockUnchecked { observers in
            defer { observers[id] = receive }

            return observers.isEmpty
        }

        if isFirst { start() }

        return ObservationToken { [weak self] in self?.forget(id) }
    }
}

private extension MotionInput {
    func forget(_ id: UUID) {
        let isLast = observers.withLockUnchecked { observers in
            observers[id] = nil

            return observers.isEmpty
        }

        if isLast { sensor.stop() }
    }

    func start() {
        guard sensor.isAvailable else { return }

        sensor.start(interval: updateInterval) { [weak self] reading in
            self?.deliver(reading)
        }
    }

    func deliver(_ reading: MotionReading) {
        let receivers = observers.withLockUnchecked { Array($0.values) }

        for receive in receivers {
            receive(reading)
        }
    }
}
