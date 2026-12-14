import Foundation
import Testing
@testable import GPURendering

struct GPUFramePolicyTests {
    @Test(arguments: PolicyCase.all)
    private func decisionFollowsTheSurfaceConditions(_ policyCase: PolicyCase) {
        #expect(policyCase.inputs.decision == policyCase.expected)
    }

    private struct PolicyCase: Sendable, CustomTestStringConvertible {
        let testDescription: String
        let inputs: GPUFramePolicyInputs
        let expected: GPUFrameDecision

        static let all: [PolicyCase] = [
            PolicyCase(
                testDescription: "off screen stops drawing",
                inputs: GPUFramePolicyInputs(isVisible: false),
                expected: decision(running: false, fps: 60, scale: 1, motion: true, frozen: false, plain: false)
            ),
            PolicyCase(
                testDescription: "inactive app stops drawing",
                inputs: GPUFramePolicyInputs(isAppActive: false),
                expected: decision(running: false, fps: 60, scale: 1, motion: true, frozen: false, plain: false)
            ),
            PolicyCase(
                testDescription: "reduce motion turns motion off and freezes time",
                inputs: GPUFramePolicyInputs(reduceMotion: true),
                expected: decision(running: true, fps: 60, scale: 1, motion: false, frozen: true, plain: false)
            ),
            PolicyCase(
                testDescription: "low power caps the frame rate",
                inputs: GPUFramePolicyInputs(lowPower: true),
                expected: decision(running: true, fps: 30, scale: 1, motion: true, frozen: false, plain: false)
            ),
            PolicyCase(
                testDescription: "serious heat caps the frame rate",
                inputs: GPUFramePolicyInputs(thermalState: .serious),
                expected: decision(running: true, fps: 30, scale: 1, motion: true, frozen: false, plain: false)
            ),
            PolicyCase(
                testDescription: "critical heat caps the frame rate and halves the resolution",
                inputs: GPUFramePolicyInputs(thermalState: .critical),
                expected: decision(running: true, fps: 30, scale: 0.5, motion: true, frozen: false, plain: false)
            ),
            PolicyCase(
                testDescription: "budget threeQuarterScale draws at three quarters resolution",
                inputs: GPUFramePolicyInputs(budgetLevel: .threeQuarterScale),
                expected: decision(running: true, fps: 30, scale: 0.75, motion: true, frozen: false, plain: false)
            ),
            PolicyCase(
                testDescription: "budget plain stops drawing with motion off",
                inputs: GPUFramePolicyInputs(budgetLevel: .plain),
                expected: decision(running: false, fps: 30, scale: 0.5, motion: false, frozen: false, plain: true)
            ),
            PolicyCase(
                testDescription: "critical heat and budget threeQuarterScale take the lower resolution",
                inputs: GPUFramePolicyInputs(thermalState: .critical, budgetLevel: .threeQuarterScale),
                expected: decision(running: true, fps: 30, scale: 0.5, motion: true, frozen: false, plain: false)
            )
        ]
    }
}

private func decision(
    running: Bool,
    fps: Int,
    scale: Double,
    motion: Bool,
    frozen: Bool,
    plain: Bool
) -> GPUFrameDecision {
    GPUFrameDecision(
        isRunning: running,
        framesPerSecond: fps,
        resolutionScale: scale,
        motionEnabled: motion,
        timeFrozen: frozen,
        goesPlain: plain
    )
}

struct GPUBudgetTrackerTests {
    @Test func fewSlowFramesDoNothing() {
        var tracker = GPUBudgetTracker()
        var clock = FrameClock()

        clock.record(slowFrames: GPUBudgetTracker.overBudgetFrames - 1, into: &tracker)
        clock.record(fastFrames: 1, into: &tracker)
        clock.record(slowFrames: GPUBudgetTracker.overBudgetFrames - 1, into: &tracker)

        #expect(tracker.level == .full)
    }

    @Test func repeatedSlowFramesStepDownInOrderThenGoPlain() {
        var tracker = GPUBudgetTracker()
        var clock = FrameClock()

        let levels = (0 ..< 4).map { _ in
            clock.record(slowFrames: GPUBudgetTracker.overBudgetFrames, into: &tracker)
            return tracker.level
        }

        #expect(levels == [.halfRate, .threeQuarterScale, .halfScale, .plain])
    }

    @Test func calmPeriodStepsBackUpOneLevel() {
        var tracker = GPUBudgetTracker()
        var clock = FrameClock()
        clock.record(slowFrames: GPUBudgetTracker.overBudgetFrames * 2, into: &tracker)

        clock.record(fastFrames: clock.frames(lasting: GPUBudgetTracker.initialCalmPeriod) + 2, into: &tracker)

        #expect(tracker.level == .halfRate)
    }

    @Test func calmPeriodCutShortDoesNotStepUp() {
        var tracker = GPUBudgetTracker()
        var clock = FrameClock()
        clock.record(slowFrames: GPUBudgetTracker.overBudgetFrames, into: &tracker)

        clock.record(fastFrames: clock.frames(lasting: GPUBudgetTracker.initialCalmPeriod) - 2, into: &tracker)
        tracker.record(gpuMilliseconds: 20, frameMilliseconds: FrameClock.frameMilliseconds, at: clock.tick())
        clock.record(fastFrames: clock.frames(lasting: GPUBudgetTracker.initialCalmPeriod) - 2, into: &tracker)

        #expect(tracker.level == .halfRate)
    }

    @Test func plainIsSticky() {
        var tracker = GPUBudgetTracker()
        var clock = FrameClock()
        clock.record(slowFrames: GPUBudgetTracker.overBudgetFrames * 4, into: &tracker)

        clock.record(fastFrames: clock.frames(lasting: GPUBudgetTracker.initialCalmPeriod * 3), into: &tracker)

        #expect(tracker.level == .plain)
    }

    @Test func gpuTimeAboveTheFrameIntervalStepsDown() {
        let levels = [1_000.0 / 60, 1_000.0 / 30].map { frameMilliseconds in
            levelAfterOverBudgetFrames(gpuMilliseconds: 20, frameMilliseconds: frameMilliseconds)
        }

        #expect(levels == [.halfRate, .full])
    }

    @Test func stepDownAfterAStepUpDoublesTheCalmPeriod() {
        var tracker = GPUBudgetTracker()
        var clock = FrameClock()
        clock.record(slowFrames: GPUBudgetTracker.overBudgetFrames, into: &tracker)
        clock.record(fastFrames: clock.frames(lasting: GPUBudgetTracker.initialCalmPeriod) + 2, into: &tracker)
        clock.record(slowFrames: GPUBudgetTracker.overBudgetFrames, into: &tracker)

        clock.record(fastFrames: clock.frames(lasting: GPUBudgetTracker.initialCalmPeriod) + 2, into: &tracker)
        let levelAfterInitialCalmPeriod = tracker.level
        clock.record(fastFrames: clock.frames(lasting: GPUBudgetTracker.initialCalmPeriod), into: &tracker)

        #expect([levelAfterInitialCalmPeriod, tracker.level] == [.halfRate, .full])
    }

    @Test func calmPeriodStopsGrowingAtSixtySeconds() {
        var tracker = GPUBudgetTracker()
        var clock = FrameClock()
        let calmLongerThanAnyPeriod: TimeInterval = 120

        for _ in 0 ..< 5 {
            clock.record(slowFrames: GPUBudgetTracker.overBudgetFrames, into: &tracker)
            clock.record(fastFrames: clock.frames(lasting: calmLongerThanAnyPeriod), into: &tracker)
        }
        clock.record(slowFrames: GPUBudgetTracker.overBudgetFrames, into: &tracker)

        clock.record(fastFrames: clock.frames(lasting: 60) + 2, into: &tracker)

        #expect(tracker.level == .full)
    }

    @Test func stepDownWithoutAStepUpInBetweenKeepsTheInitialCalmPeriod() {
        var tracker = GPUBudgetTracker()
        var clock = FrameClock()
        clock.record(slowFrames: GPUBudgetTracker.overBudgetFrames * 2, into: &tracker)

        clock.record(fastFrames: clock.frames(lasting: GPUBudgetTracker.initialCalmPeriod) + 2, into: &tracker)

        #expect(tracker.level == .halfRate)
    }
}

/// The level after enough over-budget frames to step a fresh tracker down once.
private func levelAfterOverBudgetFrames(gpuMilliseconds: Double, frameMilliseconds: Double) -> GPUBudgetLevel {
    var tracker = GPUBudgetTracker()
    for _ in 0 ..< GPUBudgetTracker.overBudgetFrames {
        tracker.record(gpuMilliseconds: gpuMilliseconds, frameMilliseconds: frameMilliseconds, at: 0)
    }
    return tracker.level
}

/// Frames a thirtieth of a second apart, so the tests read time from frame counts and not from a clock.
private struct FrameClock {
    static let interval: TimeInterval = 1.0 / 30
    static let frameMilliseconds = interval * 1_000
    static let slowMilliseconds = 40.0
    static let fastMilliseconds = 5.0

    private var frame = 0

    func frames(lasting duration: TimeInterval) -> Int {
        Int((duration / Self.interval).rounded())
    }

    mutating func tick() -> TimeInterval {
        defer { frame += 1 }
        return TimeInterval(frame) * Self.interval
    }

    mutating func record(slowFrames count: Int, into tracker: inout GPUBudgetTracker) {
        for _ in 0 ..< count {
            tracker.record(
                gpuMilliseconds: Self.slowMilliseconds,
                frameMilliseconds: Self.frameMilliseconds,
                at: tick()
            )
        }
    }

    mutating func record(fastFrames count: Int, into tracker: inout GPUBudgetTracker) {
        for _ in 0 ..< count {
            tracker.record(
                gpuMilliseconds: Self.fastMilliseconds,
                frameMilliseconds: Self.frameMilliseconds,
                at: tick()
            )
        }
    }
}
