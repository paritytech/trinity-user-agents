import CoreMotion
import Foundation
import Testing
import UIKit
@testable import GPURendering
@testable import PolkadotUI

/// Pushes gravity readings by hand and counts how many subscriptions are live.
private final class StubMotionInput: MotionInputProtocol, @unchecked Sendable {
    let updateInterval: TimeInterval = 1.0 / 40
    private(set) var activeSubscriptions = 0
    private var receivers: [UUID: @Sendable (MotionReading) -> Void] = [:]

    func observe(_ receive: @escaping @Sendable (MotionReading) -> Void) -> ObservationToken {
        let id = UUID()
        receivers[id] = receive
        activeSubscriptions += 1
        return ObservationToken { [weak self] in
            self?.receivers[id] = nil
            self?.activeSubscriptions -= 1
        }
    }

    func push(_ gravity: CMAcceleration, times: Int = 1) {
        let reading = MotionReading(gravity: gravity, yaw: 0, pitch: 0, roll: 0, rotationMatrix: CMRotationMatrix())
        for _ in 0 ..< times {
            for receive in receivers.values {
                receive(reading)
            }
        }
    }
}

/// Posts on an injected notification center, so the state changes the way the system changes it.
@MainActor
@Suite("Card effect motion engine")
struct CardEffectMotionEngineTests {
    private let restingGravity = CMAcceleration(x: 0, y: 0, z: -1)
    private let tiltedGravity = CMAcceleration(x: 0.3, y: 0, z: -1)

    @Test func reduceMotionKeepsTheTiltAtRestAndHoldsNoSubscription() {
        let center = NotificationCenter()
        var readings = GPUSystemReadings.resting
        readings.reduceMotion = true
        let state = GPUSystemState(center: center, readings: { readings })
        let source = StubMotionInput()
        let engine = CardEffectMotionEngine(source: source, systemState: state)

        engine.retain()
        source.push(restingGravity, times: 30)
        source.push(tiltedGravity, times: 30)

        #expect(engine.tilt == .zero)
        #expect(source.activeSubscriptions == 0)
    }

    @Test func turningReduceMotionOnResetsTiltAndTurningItOffWarmsUpAgain() async {
        let center = NotificationCenter()
        var readings = GPUSystemReadings.resting
        let state = GPUSystemState(center: center, readings: { readings })
        let source = StubMotionInput()
        let engine = CardEffectMotionEngine(source: source, systemState: state)

        engine.retain()
        source.push(restingGravity, times: 30)
        source.push(tiltedGravity)
        #expect(engine.tilt != .zero)

        readings.reduceMotion = true
        await postAndAwaitChange(UIAccessibility.reduceMotionStatusDidChangeNotification, on: center, state: state)
        #expect(engine.tilt == .zero)
        #expect(source.activeSubscriptions == 0)

        readings.reduceMotion = false
        await postAndAwaitChange(UIAccessibility.reduceMotionStatusDidChangeNotification, on: center, state: state)
        #expect(source.activeSubscriptions == 1)

        // The reference is captured again, so a held tilt becomes the new neutral.
        source.push(tiltedGravity, times: 31)
        #expect(engine.tilt == .zero)
    }

    @Test func lowPowerAppliesEverySecondReadingUntilItTurnsOff() async {
        let center = NotificationCenter()
        var readings = GPUSystemReadings.resting
        readings.lowPower = true
        let state = GPUSystemState(center: center, readings: { readings })
        let source = StubMotionInput()
        let engine = CardEffectMotionEngine(source: source, systemState: state)

        engine.retain()
        // At 30 fps, 60 readings at 40 Hz apply 30 times, which sets the reference.
        source.push(restingGravity, times: 60)
        source.push(tiltedGravity)
        #expect(engine.tilt == .zero)

        source.push(tiltedGravity)
        let tiltAfterAppliedReading = engine.tilt
        #expect(tiltAfterAppliedReading != .zero)

        readings.lowPower = false
        await postAndAwaitChange(.NSProcessInfoPowerStateDidChange, on: center, state: state)
        source.push(tiltedGravity)
        #expect(engine.tilt != tiltAfterAppliedReading)
    }
}

private extension GPUSystemReadings {
    static let resting = GPUSystemReadings(
        isAppActive: true,
        reduceMotion: false,
        lowPower: false,
        thermalState: .nominal
    )
}

/// Returns once the state has handled the notification and every observer it calls has run,
/// so the engine has already re-decided when the test continues.
@MainActor
private func postAndAwaitChange(
    _ name: Notification.Name,
    on center: NotificationCenter,
    state: GPUSystemState
) async {
    let (changes, continuation) = AsyncStream.makeStream(of: Void.self)
    let token = state.observe { continuation.yield() }
    center.post(name: name, object: nil)

    var iterator = changes.makeAsyncIterator()
    _ = await iterator.next()
    withExtendedLifetime(token) {}
}
