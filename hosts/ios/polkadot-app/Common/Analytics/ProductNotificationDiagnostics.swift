import Foundation
import IssueMonitoring
import TrUAPIHost

/// Records the troubleshooting trail for product notifications through the shared host-event path.
///
/// A booking that was refused or that failed is a signal the core's marker
/// table names, so it goes out as the table spells it rather than as a step of
/// the trail.
struct ProductNotificationDiagnostics: Sendable {
    /// Which step of a booking failed.
    enum Reason: String {
        case sweepFailed = "sweep_failed"
        case readFailed = "read_failed"
        case addFailed = "add_failed"
        case storeFailed = "store_failed"
    }

    private let recorder: any HostEventRecording
    private let markers: HostMarkerReporter
    private let origin: HostEventOrigin
    private let monotonicMilliseconds: @Sendable () -> Int

    init(
        recorder: any HostEventRecording = NoopHostEventRecorder(),
        origin: HostEventOrigin = .current,
        monotonicMilliseconds: @escaping @Sendable () -> Int = { HostEventClock.monotonicMilliseconds() }
    ) {
        self.recorder = recorder
        markers = HostMarkerReporter(recorder: recorder, origin: origin)
        self.origin = origin
        self.monotonicMilliseconds = monotonicMilliseconds
    }

    func scheduled(entry: ScheduledNotificationEntry, scheduledAtMs: UInt64? = nil) {
        record(.scheduled, event: ProductNotificationEvent(entry: entry, scheduledAtMs: scheduledAtMs))
    }

    /// The host booked nothing because its own store was already full, holding `booked` of them.
    func refused(productId: ProductId, booked: UInt64) {
        markers.report(.productNotificationLimitReached, attributes: [
            CoreAttribute(key: "product", value: .text(value: productId.rawValue)),
            CoreAttribute(key: "booked", value: .count(value: booked))
        ])
    }

    /// The booking did not reach the system and the store together.
    func notScheduled(
        productId: ProductId,
        notificationId: UInt32?,
        reason: Reason,
        error: Error
    ) {
        var attributes = [
            CoreAttribute(key: "product", value: .text(value: productId.rawValue)),
            CoreAttribute(key: "reason", value: .text(value: reason.rawValue)),
            CoreAttribute(key: "error_type", value: .text(value: String(reflecting: type(of: error))))
        ]

        if let notificationId {
            attributes.append(CoreAttribute(key: "notification_id", value: .count(value: UInt64(notificationId))))
        }

        markers.report(.productNotificationNotScheduled, attributes: attributes)
    }

    func cancelled(entry: ScheduledNotificationEntry) {
        record(.cancelled, event: ProductNotificationEvent(entry: entry))
    }

    func delivered(entry: ScheduledNotificationEntry, deliveredAt: Date) {
        record(.delivered, event: ProductNotificationEvent(entry: entry, deliveredAt: deliveredAt))
    }

    func gone(entry: ScheduledNotificationEntry) {
        record(.gone, event: ProductNotificationEvent(entry: entry))
    }

    func shown(identifier: String, userInfo: [AnyHashable: Any], deliveredAt: Date) {
        record(.shown, identifier: identifier, userInfo: userInfo, deliveredAt: deliveredAt)
    }

    func suppressed(identifier: String, userInfo: [AnyHashable: Any], deliveredAt: Date) {
        record(.suppressed, identifier: identifier, userInfo: userInfo, deliveredAt: deliveredAt)
    }

    func tapped(identifier: String, userInfo: [AnyHashable: Any], deliveredAt: Date) {
        record(.tapped, identifier: identifier, userInfo: userInfo, deliveredAt: deliveredAt)
    }
}

private extension ProductNotificationDiagnostics {
    /// Only a notification a product scheduled produces an event.
    func record(
        _ step: ProductNotificationEvent.Step,
        identifier: String,
        userInfo: [AnyHashable: Any],
        deliveredAt: Date
    ) {
        guard let event = ProductNotificationEvent(identifier: identifier, userInfo: userInfo, deliveredAt: deliveredAt)
        else {
            return
        }
        record(step, event: event)
    }

    func record(_ step: ProductNotificationEvent.Step, event: ProductNotificationEvent) {
        recorder.record(
            event.hostEvent(step: step, origin: origin, monotonicMilliseconds: monotonicMilliseconds())
        )
    }
}

private extension ProductNotificationEvent {
    init(entry: ScheduledNotificationEntry, deliveredAt: Date? = nil, scheduledAtMs: UInt64? = nil) {
        self.init(
            productId: entry.productId,
            notificationId: entry.notificationId,
            deliveredAt: deliveredAt,
            scheduledAtMs: scheduledAtMs
        )
    }
}
