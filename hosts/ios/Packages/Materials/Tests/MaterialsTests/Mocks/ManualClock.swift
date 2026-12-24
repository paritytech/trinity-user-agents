import Foundation
import Testing

/// A clock that moves only when a test sets `elapsed`.
final class ManualClock: Clock, @unchecked Sendable {
    struct Instant: InstantProtocol {
        let offset: Duration

        func advanced(by duration: Duration) -> Instant {
            Instant(offset: offset + duration)
        }

        func duration(to other: Instant) -> Duration {
            other.offset - offset
        }

        static func < (lhs: Instant, rhs: Instant) -> Bool {
            lhs.offset < rhs.offset
        }
    }

    var elapsed = Duration.zero

    var now: Instant {
        Instant(offset: elapsed)
    }

    var minimumResolution: Duration {
        .zero
    }

    func sleep(until _: Instant, tolerance _: Duration?) async throws {
        Issue.record("The Base scheduler never sleeps on its clock")
    }
}
