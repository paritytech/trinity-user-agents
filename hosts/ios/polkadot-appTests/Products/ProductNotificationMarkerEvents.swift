import Foundation
import IssueMonitoring
@testable import polkadot_app

/// The host event the core's marker table builds for a product notification signal, spelled out field by field.
///
/// Every key is written here rather than read back from the record, so a key the table stops declaring, or one it
/// never declared, fails the test that asserts it.
func expectedProductNotificationMarkerEvent(
    _ marker: String,
    level: HostLogLevel,
    productId: String,
    tags: [String: String] = [:],
    extras: [String: HostEventValue] = [:]
) -> HostEvent {
    let name = "truapi.product_notification.\(marker)"

    let originTags = [
        "host.platform": "ios",
        "host.app_variant": "test",
        "host.native_app_version": "1.2.3",
        "host.os_version": "26.5",
        "host.launch_id": "d93fe846-8f3c-4cfa-a440-402b6f7b43d3",
        "product": productId
    ]

    var expectedExtras: [String: HostEventValue] = ["host.app_build": .integer(456)]
    expectedExtras.merge(extras) { _, new in new }

    return HostEvent(
        name: name,
        level: level,
        fingerprint: [name],
        tags: originTags.merging(tags) { _, new in new },
        extras: expectedExtras,
        counters: [:]
    )
}

/// The event a booking the host refused reports, for a store already holding `booked` of them.
func expectedLimitReachedMarkerEvent(productId: String, booked: Int) -> HostEvent {
    expectedProductNotificationMarkerEvent(
        "limit_reached",
        level: .warning,
        productId: productId,
        extras: ["booked": .integer(booked)]
    )
}

/// The event a booking that failed at `reason` reports, for an error of type `error`.
func expectedNotScheduledMarkerEvent(
    productId: String,
    id: UInt32?,
    reason: String,
    error: Any.Type
) -> HostEvent {
    var extras: [String: HostEventValue] = [:]
    extras["notification_id"] = id.map { .integer(Int($0)) }

    return expectedProductNotificationMarkerEvent(
        "not_scheduled",
        level: .error,
        productId: productId,
        tags: ["reason": reason, "error_type": String(reflecting: error)],
        extras: extras
    )
}
