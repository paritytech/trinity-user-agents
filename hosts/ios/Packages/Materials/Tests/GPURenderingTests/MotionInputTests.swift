import CoreMotion
import Testing
@testable import GPURendering

struct MotionInputTests {
    @Test func watchersShareOneSensorStartedAtFortyHertz() {
        let sensor = StubMotionSensor()
        let input = MotionInput(sensor: sensor)

        let tokens = [input.observe { _ in }, input.observe { _ in }]

        #expect(sensor.starts == [1.0 / 40])
        withExtendedLifetime(tokens) {}
    }

    @Test func releasingLastTokenStopsSensor() {
        let sensor = StubMotionSensor()
        let input = MotionInput(sensor: sensor)
        var tokens = [input.observe { _ in }, input.observe { _ in }]

        tokens.removeLast()
        #expect(sensor.stopCount == 0)

        tokens.removeLast()
        #expect(sensor.stopCount == 1)
    }

    @Test func everyWatcherReceivesTheSameReading() {
        let sensor = StubMotionSensor()
        let input = MotionInput(sensor: sensor)
        var firstReadings: [Double] = []
        var secondReadings: [Double] = []
        let tokens = [
            input.observe { firstReadings.append($0.gravity.x) },
            input.observe { secondReadings.append($0.gravity.x) }
        ]

        sensor.deliver(reading(gravityX: 0.42))

        #expect([firstReadings, secondReadings] == [[0.42], [0.42]])
        withExtendedLifetime(tokens) {}
    }
}

private func reading(gravityX: Double) -> MotionReading {
    MotionReading(gravity: CMAcceleration(x: gravityX, y: -1, z: 0), rotationMatrix: CMRotationMatrix())
}

private final class StubMotionSensor: MotionSensorProtocol {
    let isAvailable = true
    private(set) var starts: [TimeInterval] = []
    private(set) var stopCount = 0
    private var handler: ((MotionReading) -> Void)?

    func start(interval: TimeInterval, handler: @escaping (MotionReading) -> Void) {
        starts.append(interval)
        self.handler = handler
    }

    func stop() {
        stopCount += 1
        handler = nil
    }

    func deliver(_ reading: MotionReading) {
        handler?(reading)
    }
}
