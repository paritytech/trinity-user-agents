import Foundation
import IssueMonitoring

final class RecordingHostBreadcrumbRecorder: HostBreadcrumbRecording, @unchecked Sendable {
    struct Crumb: Equatable {
        let marker: String
        let level: HostLogLevel
        let attributes: [String: HostLogAttribute]
    }

    private let lock = NSLock()
    private var recorded: [Crumb] = []

    var crumbs: [Crumb] {
        lock.withLock { recorded }
    }

    func record(marker: String, level: HostLogLevel, attributes: [String: HostLogAttribute]) {
        lock.withLock {
            recorded.append(Crumb(marker: marker, level: level, attributes: attributes))
        }
    }
}
