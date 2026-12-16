import Foundation
import IssueMonitoring
import SwiftyBeaver

/// Forwards `[truapi.*]` lines at info and above to a `HostLogSink`, as the Android host does with its
/// `truapi.*` Timber tags. A core event arrives with a `CoreEventContext` and reaches the sink as its marker,
/// with its attributes as fields, and goes on the trail a later crash carries. Every other line
/// stays on the device, and a line carrying free text goes on no trail, since only a marker the
/// table exports has attributes it declared.
///
/// How many of the forwarded lines reach Sentry is decided at the SDK's own gate, in `HostLogFilter`.
final class HostLogSinkDestination: BaseDestination {
    private let sink: HostLogSink
    private let breadcrumbs: HostBreadcrumbRecording

    init(sink: HostLogSink, breadcrumbs: HostBreadcrumbRecording = NoopHostBreadcrumbRecorder()) {
        self.sink = sink
        self.breadcrumbs = breadcrumbs
        super.init()
        minLevel = .info
        // The trail is read at the moment a crash is written, so a marker goes on
        // it on the thread that raised it rather than whenever this destination's
        // queue next runs. Nothing reached from `send` logs back through here, so
        // the sync this costs cannot re-enter.
        asynchronously = false
    }

    override func send(
        _ level: SwiftyBeaver.Level,
        msg: String,
        thread _: String,
        file _: String,
        function _: String,
        line _: Int,
        context: Any? = nil
    ) -> String? {
        guard let line = TaggedLogLine(msg), line.tag.hasPrefix("truapi.") else { return nil }

        if let event = context as? CoreEventContext {
            sink.log(level: level.hostLogLevel, tag: line.tag, message: event.marker, attributes: event.attributes)
            breadcrumbs.record(marker: event.marker, level: level.hostLogLevel, attributes: event.attributes)
            return nil
        }
        sink.log(level: level.hostLogLevel, tag: line.tag, message: line.message)
        return nil
    }
}

/// A message written as `[<tag>] <message>`, the shape `TaggedLogger` and the TrUAPI code produce.
struct TaggedLogLine: Equatable {
    let tag: String
    let message: String

    init?(_ text: String) {
        guard
            text.hasPrefix("["),
            let tagEnd = text.range(of: "] ")
        else {
            return nil
        }

        tag = String(text[text.index(after: text.startIndex) ..< tagEnd.lowerBound])
        message = String(text[tagEnd.upperBound...])
    }

    init(tag: String, message: String) {
        self.tag = tag
        self.message = message
    }
}

private extension SwiftyBeaver.Level {
    var hostLogLevel: HostLogLevel {
        switch self {
        case .verbose,
             .debug,
             .info:
            .info
        case .warning:
            .warning
        case .error,
             .critical,
             .fault:
            .error
        }
    }
}
