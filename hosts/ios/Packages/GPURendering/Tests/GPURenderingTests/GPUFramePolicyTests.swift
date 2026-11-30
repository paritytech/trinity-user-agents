import Foundation
import Testing
@testable import GPURendering

struct GPUFramePolicyTests {
    @Test func fullConditionsRunAtFullRateAndResolution() {
        let decision = GPUFramePolicy.decision(for: GPUFramePolicyInputs())

        #expect(decision == GPUFrameDecision(
            isRunning: true,
            framesPerSecond: 60,
            resolutionScale: 1,
            motionEnabled: true,
            timeFrozen: false,
            goesPlain: false
        ))
    }

    @Test func offScreenSurfaceStopsDrawing() {
        let decision = GPUFramePolicy.decision(for: GPUFramePolicyInputs(isVisible: false))

        #expect(!decision.isRunning)
    }

    @Test func inactiveAppStopsDrawing() {
        let decision = GPUFramePolicy.decision(for: GPUFramePolicyInputs(isAppActive: false))

        #expect(!decision.isRunning)
    }

    @Test func reduceMotionTurnsMotionOffAndFreezesTime() {
        let decision = GPUFramePolicy.decision(for: GPUFramePolicyInputs(reduceMotion: true))

        #expect(decision == GPUFrameDecision(
            isRunning: true,
            framesPerSecond: 60,
            resolutionScale: 1,
            motionEnabled: false,
            timeFrozen: true,
            goesPlain: false
        ))
    }

    @Test func lowPowerCapsFrameRate() {
        let decision = GPUFramePolicy.decision(for: GPUFramePolicyInputs(lowPower: true))

        #expect(decision == runningDecision(framesPerSecond: 30, resolutionScale: 1))
    }

    @Test func seriousThermalStateCapsFrameRate() {
        let decision = GPUFramePolicy.decision(for: GPUFramePolicyInputs(thermalState: .serious))

        #expect(decision == runningDecision(framesPerSecond: 30, resolutionScale: 1))
    }

    @Test func criticalThermalStateCapsFrameRateAndHalvesResolution() {
        let decision = GPUFramePolicy.decision(for: GPUFramePolicyInputs(thermalState: .critical))

        #expect(decision == runningDecision(framesPerSecond: 30, resolutionScale: 0.5))
    }

    @Test func budgetLevelsLowerFrameRateThenResolution() {
        let steps = GPUBudgetLevel.allCases.map { level in
            let decision = GPUFramePolicy.decision(for: GPUFramePolicyInputs(budgetLevel: level))
            return Step(framesPerSecond: decision.framesPerSecond, scale: decision.resolutionScale)
        }

        #expect(steps == [
            Step(framesPerSecond: 60, scale: 1),
            Step(framesPerSecond: 30, scale: 1),
            Step(framesPerSecond: 30, scale: 0.75),
            Step(framesPerSecond: 30, scale: 0.5),
            Step(framesPerSecond: 30, scale: 0.5)
        ])
    }

    @Test func plainStopsDrawingWithMotionOff() {
        let decision = GPUFramePolicy.decision(for: GPUFramePolicyInputs(budgetLevel: .plain))

        #expect(decision == GPUFrameDecision(
            isRunning: false,
            framesPerSecond: 30,
            resolutionScale: 0.5,
            motionEnabled: false,
            timeFrozen: false,
            goesPlain: true
        ))
    }
}

private func runningDecision(framesPerSecond: Int, resolutionScale: Double) -> GPUFrameDecision {
    GPUFrameDecision(
        isRunning: true,
        framesPerSecond: framesPerSecond,
        resolutionScale: resolutionScale,
        motionEnabled: true,
        timeFrozen: false,
        goesPlain: false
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

        clock.record(fastFrames: clock.frames(lasting: GPUBudgetTracker.calmPeriod) + 2, into: &tracker)

        #expect(tracker.level == .halfRate)
    }

    @Test func calmPeriodCutShortDoesNotStepUp() {
        var tracker = GPUBudgetTracker()
        var clock = FrameClock()
        clock.record(slowFrames: GPUBudgetTracker.overBudgetFrames, into: &tracker)

        clock.record(fastFrames: clock.frames(lasting: GPUBudgetTracker.calmPeriod) - 2, into: &tracker)
        tracker.record(gpuMilliseconds: 20, at: clock.tick())
        clock.record(fastFrames: clock.frames(lasting: GPUBudgetTracker.calmPeriod) - 2, into: &tracker)

        #expect(tracker.level == .halfRate)
    }

    @Test func plainIsSticky() {
        var tracker = GPUBudgetTracker()
        var clock = FrameClock()
        clock.record(slowFrames: GPUBudgetTracker.overBudgetFrames * 4, into: &tracker)

        clock.record(fastFrames: clock.frames(lasting: GPUBudgetTracker.calmPeriod * 3), into: &tracker)

        #expect(tracker.level == .plain)
    }
}

private struct Step: Equatable {
    let framesPerSecond: Int
    let scale: Double
}

/// Frames a thirtieth of a second apart, so the tests read time from frame counts and not from a clock.
private struct FrameClock {
    static let interval: TimeInterval = 1.0 / 30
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
            tracker.record(gpuMilliseconds: Self.slowMilliseconds, at: tick())
        }
    }

    mutating func record(fastFrames count: Int, into tracker: inout GPUBudgetTracker) {
        for _ in 0 ..< count {
            tracker.record(gpuMilliseconds: Self.fastMilliseconds, at: tick())
        }
    }
}
