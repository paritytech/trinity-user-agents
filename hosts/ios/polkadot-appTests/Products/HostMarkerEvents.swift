import Foundation
import IssueMonitoring
@testable import polkadot_app

/// The build every host-event suite describes to the table.
let testHostEventOrigin = HostEventOrigin(
    launchID: UUID(uuidString: "D93FE846-8F3C-4CFA-A440-402B6F7B43D3")!,
    osVersion: "26.5",
    appVersion: "1.2.3",
    appBuild: 456,
    appVariant: "test"
)

/// What `testHostEventOrigin` becomes in a marker event, which is the table's shared host origin
/// group.
///
/// Every key is written here rather than read back from the record, so a key a host stops offering,
/// or one the table never declared, fails the tests that assert against it. It lives in one place so
/// that a change to the group costs one edit rather than one per signal.
let hostOriginTags = [
    "host.platform": "ios",
    "host.app_variant": "test",
    "host.native_app_version": "1.2.3",
    "host.os_version": "26.5",
    "host.launch_id": "d93fe846-8f3c-4cfa-a440-402b6f7b43d3"
]

/// The origin keys that are counts rather than text, so Sentry holds them as extras.
let hostOriginExtras: [String: HostEventValue] = ["host.app_build": .integer(456)]

/// The trail entry the core's marker table builds for `target`.
///
/// It carries the same declared attributes as that marker's event, each in the
/// shape a trail holds it, so a key the table stops declaring fails here too.
func expectedHostMarkerCrumb(
    _ target: String,
    level: HostLogLevel,
    attributes: [String: HostLogAttribute] = [:]
) -> RecordingHostBreadcrumbRecorder.Crumb {
    var declared: [String: HostLogAttribute] = [:]

    for (key, value) in hostOriginTags {
        declared[key] = .text(value)
    }

    for (key, value) in hostOriginExtras {
        if case let .integer(number) = value {
            declared[key] = .count(number)
        }
    }

    return RecordingHostBreadcrumbRecorder.Crumb(
        marker: target,
        level: level,
        attributes: declared.merging(attributes) { _, new in new }
    )
}

/// The host event the core's marker table builds for `target`, spelled out field by field.
func expectedHostMarkerEvent(
    _ target: String,
    level: HostLogLevel,
    tags: [String: String] = [:],
    extras: [String: HostEventValue] = [:]
) -> HostEvent {
    HostEvent(
        name: target,
        level: level,
        fingerprint: [target],
        tags: hostOriginTags.merging(tags) { _, new in new },
        extras: hostOriginExtras.merging(extras) { _, new in new },
        counters: [:]
    )
}
