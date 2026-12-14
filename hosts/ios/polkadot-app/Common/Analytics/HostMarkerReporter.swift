import Foundation
import IssueMonitoring
import TrUAPIHost

/// Reports a host signal through the core's marker table.
///
/// The table decides the event's name, the level it lands at and which of the
/// offered attributes survive, so a caller chooses only which marker it raises
/// and what it knows about it. A marker the table keeps on the device reports
/// nothing.
struct HostMarkerReporter: Sendable {
    private let recorder: any HostEventRecording
    private let origin: HostEventOrigin

    init(recorder: any HostEventRecording, origin: HostEventOrigin) {
        self.recorder = recorder
        self.origin = origin
    }

    /// Offers `attributes`, and this run of this app, to `marker`.
    ///
    /// The table is asked inside the recorder's autoclosure, so a build without
    /// reporting support never crosses into the core at all.
    func report(_ marker: CoreMarker, attributes: [CoreAttribute]) {
        recorder.record(
            exportHostEvent(marker: marker, attributes: origin.coreAttributes + attributes)
                .map(HostEvent.init(record:))
        )
    }
}

extension HostEventOrigin {
    /// This run of this app, in the keys the table's shared host origin group
    /// declares. The app flavor is Android's alone, so nothing here offers one.
    var coreAttributes: [CoreAttribute] {
        var attributes = [
            CoreAttribute(key: "host.platform", value: .text(value: "ios")),
            CoreAttribute(key: "host.app_variant", value: .text(value: appVariant)),
            CoreAttribute(key: "host.os_version", value: .text(value: osVersion)),
            CoreAttribute(key: "host.launch_id", value: .text(value: launchID.uuidString.lowercased()))
        ]

        if let appVersion {
            attributes.append(CoreAttribute(key: "host.native_app_version", value: .text(value: appVersion)))
        }

        if let appBuild, let build = UInt64(exactly: appBuild) {
            attributes.append(CoreAttribute(key: "host.app_build", value: .count(value: build)))
        }

        return attributes
    }
}

extension HostEvent {
    /// The event a record the table built becomes.
    ///
    /// Nothing is added on the way through, not even the fields every other
    /// host event shares, since the record already carries what the table
    /// declared. Text is indexed and a number is not, so a signal is searched
    /// by the names it was raised with.
    init(record: HostEventRecord) {
        var tags: [String: String] = [:]
        var extras: [String: HostEventValue] = [:]

        for attribute in record.attributes {
            switch attribute.value {
            case let .text(value):
                tags[attribute.key] = value
            case let .count(value):
                extras[attribute.key] = .integer(Int(clamping: value))
            case let .flag(value):
                extras[attribute.key] = .boolean(value)
            }
        }

        self.init(name: record.marker, level: record.severity.hostLogLevel, tags: tags, extras: extras)
    }
}

private extension Severity {
    /// The level a signal of this severity lands at.
    var hostLogLevel: HostLogLevel {
        switch self {
        case .warn: .warning
        case .error: .error
        }
    }
}
