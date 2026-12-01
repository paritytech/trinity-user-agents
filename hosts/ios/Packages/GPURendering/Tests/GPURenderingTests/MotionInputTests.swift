import CoreMotion
import Testing
@testable import GPURendering

struct MotionInputTests {
    @Test func firstWatcherStartsSensor() {
        let sensor = StubMotionSensor()
        let input = MotionInput(sensor: sensor)

        let tokens = [input.observe { _ in }]

        #expect(sensor.startCount == 1)
        withExtendedLifetime(tokens) {}
    }

    @Test func secondWatcherDoesNotRestartSensor() {
        let sensor = StubMotionSensor()
        let input = MotionInput(sensor: sensor)

        let tokens = [input.observe { _ in }, input.observe { _ in }]

        #expect(sensor.startCount == 1)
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
        var firstYaws: [Double] = []
        var secondYaws: [Double] = []
        let tokens = [
            input.observe { firstYaws.append($0.yaw) },
            input.observe { secondYaws.append($0.yaw) }
        ]

        sensor.deliver(reading(yaw: 42))

        #expect([firstYaws, secondYaws] == [[42], [42]])
        withExtendedLifetime(tokens) {}
    }

    @Test func sensorRunsAtFortyHertz() {
        let sensor = StubMotionSensor()
        let input = MotionInput(sensor: sensor)

        let tokens = [input.observe { _ in }]

        #expect(sensor.startedInterval == 1.0 / 40)
        withExtendedLifetime(tokens) {}
    }
}

private func reading(yaw: Double) -> MotionReading {
    MotionReading(
        gravity: CMAcceleration(x: 0, y: -1, z: 0),
        yaw: yaw,
        pitch: 0,
        roll: 0,
        rotationMatrix: CMRotationMatrix()
    )
}

private final class StubMotionSensor: MotionSensorProtocol {
    let isAvailable = true
    private(set) var startCount = 0
    private(set) var stopCount = 0
    private(set) var startedInterval: TimeInterval?
    private var handler: ((MotionReading) -> Void)?

    func start(interval: TimeInterval, handler: @escaping (MotionReading) -> Void) {
        startCount += 1
        startedInterval = interval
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
