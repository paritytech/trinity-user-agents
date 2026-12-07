import struct TrUAPIHost.ProductId
import Foundation
import IssueMonitoring
import Testing
@testable import polkadot_app

private struct StoreError: Error {}

@Suite("Product notification diagnostics")
struct ProductNotificationDiagnosticsTests {
    private let deliveredAt = Date(timeIntervalSince1970: 2_000_000_000)
    private let recorder = RecordingHostEventRecorder()

    private var diagnostics: ProductNotificationDiagnostics {
        .recording(into: recorder)
    }

    private let productId = try! ProductId("example.dot")

    private var booking: ScheduledNotificationEntry {
        ScheduledNotificationEntry(productId: productId, notificationId: 42)
    }

    private func productInfo(deeplink: String? = nil) -> [AnyHashable: Any] {
        var info: [AnyHashable: Any] = [PushNotificationKeys.pushSource: PushNotificationSource.products.rawValue]
        info[PushNotificationKeys.deeplink] = deeplink
        return info
    }

    private func expectedEvent(
        _ step: String,
        productId: String,
        id: UInt32? = 42,
        deliveredAt: Date? = nil
    ) -> HostEvent {
        expectedProductNotificationHostEvent(step, productId: productId, id: id, deliveredAt: deliveredAt)
    }

    @Test func shownThenTappedNamesOnlyTheProductNotItsDeeplinkOrText() {
        let info = productInfo(deeplink: "example.dot/game/7")
        diagnostics.shown(identifier: "product:example.dot:42", userInfo: info, deliveredAt: deliveredAt)
        diagnostics.tapped(identifier: "product:example.dot:42", userInfo: info, deliveredAt: deliveredAt)

        #expect(
            recorder.events == [
                expectedEvent("shown", productId: "example.dot", deliveredAt: deliveredAt),
                expectedEvent("tapped", productId: "example.dot", deliveredAt: deliveredAt)
            ]
        )
    }

    @Test(arguments: [
        ("product:example.dot:42", PushNotificationSource.chat),
        ("chat:example.dot:42", .products),
        ("product::42", .products),
        ("product:example.dot", .products),
        ("product:example.dot:not-a-number", .products)
    ])
    func notificationsAProductDidNotScheduleRecordNothing(identifier: String, source: PushNotificationSource) {
        let info: [AnyHashable: Any] = [PushNotificationKeys.pushSource: source.rawValue]
        diagnostics.shown(identifier: identifier, userInfo: info, deliveredAt: deliveredAt)
        diagnostics.suppressed(identifier: identifier, userInfo: info, deliveredAt: deliveredAt)
        diagnostics.tapped(identifier: identifier, userInfo: info, deliveredAt: deliveredAt)

        #expect(recorder.events == [])
    }

    @Test func aProductIdWithAPortKeepsIt() {
        diagnostics.shown(identifier: "product:localhost:3000:42", userInfo: productInfo(), deliveredAt: deliveredAt)

        #expect(recorder.events == [expectedEvent("shown", productId: "localhost:3000", deliveredAt: deliveredAt)])
    }

    @Test func scheduledRecordsProductAndBookingId() {
        diagnostics.scheduled(entry: booking)

        #expect(recorder.events == [expectedEvent("scheduled", productId: "example.dot")])
    }

    @Test func aRefusedBookingNamesTheProductAndHowManyTheStoreHeld() {
        diagnostics.refused(productId: productId, booked: 64)

        #expect(
            recorder.events == [
                expectedProductNotificationMarkerEvent(
                    "limit_reached",
                    level: .warning,
                    productId: "example.dot",
                    extras: ["booked": .integer(64)]
                )
            ]
        )
    }

    @Test(arguments: [
        (ProductNotificationDiagnostics.Reason.sweepFailed, "sweep_failed"),
        (.readFailed, "read_failed"),
        (.addFailed, "add_failed"),
        (.storeFailed, "store_failed")
    ])
    func aFailedBookingIsAnErrorNamingItsStepItsErrorAndTheBookingId(
        reason: ProductNotificationDiagnostics.Reason,
        name: String
    ) {
        diagnostics.notScheduled(productId: productId, notificationId: 42, reason: reason, error: StoreError())

        #expect(
            recorder.events == [
                expectedProductNotificationMarkerEvent(
                    "not_scheduled",
                    level: .error,
                    productId: "example.dot",
                    tags: ["reason": name, "error_type": String(reflecting: StoreError.self)],
                    extras: ["notification_id": .integer(42)]
                )
            ]
        )
    }

    @Test func aFailureBeforeTheBookingHadAnIdCarriesNone() {
        diagnostics.notScheduled(productId: productId, notificationId: nil, reason: .sweepFailed, error: StoreError())

        #expect(
            recorder.events == [
                expectedProductNotificationMarkerEvent(
                    "not_scheduled",
                    level: .error,
                    productId: "example.dot",
                    tags: ["reason": "sweep_failed", "error_type": String(reflecting: StoreError.self)]
                )
            ]
        )
    }

    @Test func suppressedIsToldFromShown() {
        diagnostics.suppressed(identifier: "product:example.dot:42", userInfo: productInfo(), deliveredAt: deliveredAt)

        #expect(recorder.events == [expectedEvent("suppressed", productId: "example.dot", deliveredAt: deliveredAt)])
    }

    @Test func cancelledNamesTheBooking() {
        diagnostics.cancelled(entry: booking)

        #expect(recorder.events == [expectedEvent("cancelled", productId: "example.dot")])
    }

    @Test func deliveredCarriesTheTimeItFired() {
        diagnostics.delivered(entry: booking, deliveredAt: deliveredAt)

        #expect(recorder.events == [expectedEvent("delivered", productId: "example.dot", deliveredAt: deliveredAt)])
    }

    @Test func goneCarriesNoDeliveryTime() {
        diagnostics.gone(entry: booking)

        #expect(recorder.events == [expectedEvent("gone", productId: "example.dot")])
    }
}
