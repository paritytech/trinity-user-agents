import Foundation
import IssueMonitoring
@testable import polkadot_app

/// The host event the core's marker table builds for a product notification signal, which names the
/// product alongside the shared origin group.
func expectedProductNotificationMarkerEvent(
    _ marker: String,
    level: HostLogLevel,
    productId: String,
    tags: [String: String] = [:],
    extras: [String: HostEventValue] = [:]
) -> HostEvent {
    expectedHostMarkerEvent(
        "truapi.product_notification.\(marker)",
        level: level,
        tags: ["product": productId].merging(tags) { _, new in new },
        extras: extras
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
