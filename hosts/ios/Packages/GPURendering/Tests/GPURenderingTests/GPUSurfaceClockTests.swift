import Foundation
import Testing
@testable import GPURendering

struct GPUSurfaceClockTests {
    @Test func firstFrameStartsAtZero() {
        var clock = GPUSurfaceClock()

        #expect(clock.frameTime(at: 100, frozen: false) == 0)
        #expect(clock.frameTime(at: 102.5, frozen: false) == 2.5)
    }

    /// A hidden face resumes from where its time left off, not from where it would be had it kept drawing.
    @Test func pausedTimeIsNotCounted() {
        var clock = GPUSurfaceClock()
        _ = clock.frameTime(at: 10, frozen: false)

        clock.pause(at: 13)

        #expect(clock.frameTime(at: 60, frozen: false) == 3)
        #expect(clock.frameTime(at: 61, frozen: false) == 4)
    }

    @Test func pausingTwiceCountsTheGapOnce() {
        var clock = GPUSurfaceClock()
        _ = clock.frameTime(at: 0, frozen: false)

        clock.pause(at: 2)
        clock.pause(at: 9)

        #expect(clock.frameTime(at: 20, frozen: false) == 2)
    }

    @Test func frozenFramesReadZeroAndLeaveTheClockAlone() {
        var clock = GPUSurfaceClock()
        _ = clock.frameTime(at: 0, frozen: false)
        clock.pause(at: 5)

        #expect(clock.frameTime(at: 30, frozen: true) == 0)
        #expect(clock.frameTime(at: 40, frozen: false) == 5)
    }
}
