import Foundation

/// The take log a test's takers share.
@MainActor
final class Recorder {
    var log: [String] = []
}
