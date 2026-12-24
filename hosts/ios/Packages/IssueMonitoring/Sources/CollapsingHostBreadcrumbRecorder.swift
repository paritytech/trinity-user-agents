import Foundation

/// Keeps a marker raised in a loop from standing in for the whole trail.
///
/// The trail holds the newest hundred markers, so a marker that repeats enough
/// times evicts everything raised before it and a crash arrives saying one
/// thing over and over. A repeat carrying the same attributes says nothing the
/// place before it did not, so only the first of a run takes a place and
/// whatever came earlier survives.
///
/// A marker whose attributes differ is a different occurrence and takes its own
/// place, so two chains failing in turn stay apart.
public final class CollapsingHostBreadcrumbRecorder: HostBreadcrumbRecording, @unchecked Sendable {
    private struct Occurrence: Equatable {
        let marker: String
        let level: HostLogLevel
        let attributes: [String: HostLogAttribute]
    }

    private let wrapped: any HostBreadcrumbRecording
    private let lock = NSLock()
    private var last: Occurrence?

    public init(wrapping wrapped: any HostBreadcrumbRecording) {
        self.wrapped = wrapped
    }

    public func record(marker: String, level: HostLogLevel, attributes: [String: HostLogAttribute]) {
        let occurrence = Occurrence(marker: marker, level: level, attributes: attributes)
        let repeated = lock.withLock {
            defer { last = occurrence }
            return last == occurrence
        }

        guard !repeated else {
            return
        }

        wrapped.record(marker: marker, level: level, attributes: attributes)
    }
}
