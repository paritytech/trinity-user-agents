import Foundation

/// A surface's time: the seconds it has spent running since its first frame, so a pause leaves no gap.
struct GPUSurfaceClock {
    private var elapsed: TimeInterval = 0
    private var runningSince: TimeInterval?

    /// The time of a frame drawn at `now`, which starts the clock again if it was paused.
    /// A frozen frame reads 0 and leaves the clock as it is.
    mutating func frameTime(at now: TimeInterval, frozen: Bool) -> TimeInterval {
        guard !frozen else { return 0 }
        let since = runningSince ?? now
        runningSince = since
        return elapsed + now - since
    }

    mutating func pause(at now: TimeInterval) {
        guard let since = runningSince else { return }
        elapsed += now - since
        runningSince = nil
    }
}
