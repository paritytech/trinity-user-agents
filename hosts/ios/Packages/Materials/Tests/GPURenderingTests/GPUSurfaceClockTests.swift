import Foundation
import Testing
@testable import GPURendering

struct GPUSurfaceClockTests {
    @Test func firstFrameStartsAtZero() {
        var clock = GPUSurfaceClock()

        #expect(clock.frameTime(at: 100, frozen: false) == 0)
        #expect(clock.frameTime(at: 102.5, frozen: false) == 2.5)
    }

    /// A card back on screen starts its time at zero, as the Material format defines it.
    @Test func stoppedSurfaceStartsAgainAtZero() {
        var clock = GPUSurfaceClock()
        _ = clock.frameTime(at: 10, frozen: false)
        #expect(clock.frameTime(at: 13, frozen: false) == 3)

        clock.stop()

        #expect(clock.frameTime(at: 60, frozen: false) == 0)
        #expect(clock.frameTime(at: 61, frozen: false) == 1)
    }

    @Test func stoppingAStoppedClockChangesNothing() {
        var clock = GPUSurfaceClock()
        _ = clock.frameTime(at: 0, frozen: false)

        clock.stop()
        clock.stop()

        #expect(clock.frameTime(at: 20, frozen: false) == 0)
    }

    @Test func frozenFramesReadZeroAndLeaveTheClockAlone() {
        var clock = GPUSurfaceClock()
        _ = clock.frameTime(at: 0, frozen: false)

        #expect(clock.frameTime(at: 30, frozen: true) == 0)
        #expect(clock.frameTime(at: 40, frozen: false) == 40)
    }
}
