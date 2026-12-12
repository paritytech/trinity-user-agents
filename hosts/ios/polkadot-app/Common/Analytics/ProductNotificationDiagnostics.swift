import Foundation
import IssueMonitoring
import TrUAPIHost

/// Reports the two product notification signals the core's marker table names.
///
/// A booking that was refused or that failed goes out as the table spells it. The steps of a
/// booking that went normally stay on the device, since a signal with no severity can never be
/// named in the table.
struct ProductNotificationDiagnostics: Sendable {
    /// Which step of a booking failed.
    enum Reason: String {
        case sweepFailed = "sweep_failed"
        case readFailed = "read_failed"
        case addFailed = "add_failed"
        case storeFailed = "store_failed"
    }

    private let markers: HostMarkerReporter

    init(
        recorder: any HostEventRecording = NoopHostEventRecorder(),
        breadcrumbs: any HostBreadcrumbRecording = NoopHostBreadcrumbRecorder(),
        origin: HostEventOrigin = .current
    ) {
        markers = HostMarkerReporter(recorder: recorder, breadcrumbs: breadcrumbs, origin: origin)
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
}
