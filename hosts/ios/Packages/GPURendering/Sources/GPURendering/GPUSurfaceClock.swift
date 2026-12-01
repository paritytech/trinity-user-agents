import Foundation

/// A surface's time: the seconds since it started drawing. A surface that stops starts again at zero,
/// as the Material format's time does when a card comes back on screen.
struct GPUSurfaceClock {
    private var startedAt: TimeInterval?

    /// The time of a frame drawn at `now`, which starts the clock if it was stopped.
    /// A frozen frame reads 0 and leaves the clock as it is.
    mutating func frameTime(at now: TimeInterval, frozen: Bool) -> TimeInterval {
        guard !frozen else { return 0 }
        let start = startedAt ?? now
        startedAt = start
        return now - start
    }

    mutating func stop() {
        startedAt = nil
    }
}
