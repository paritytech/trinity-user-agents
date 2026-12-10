import Foundation

/// The time and the take log a test's scheduler and take closures share.
@MainActor
final class Recorder {
    var elapsed = Duration.zero
    var log: [String] = []
}
