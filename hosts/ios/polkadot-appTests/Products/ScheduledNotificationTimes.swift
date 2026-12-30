import Foundation
import FoundationExt

/// The `scheduledAtMs` of a notification that is an hour ahead.
func inAnHour() -> UInt64 {
    UInt64(Date(timeIntervalSinceNow: .secondsInHour).timeIntervalSince1970.milliseconds)
}
