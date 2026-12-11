import struct TrUAPIHost.ProductId
import Foundation
import IssueMonitoring
import Testing
@testable import polkadot_app

@Suite("Product notification diagnostics")
struct ProductNotificationDiagnosticsTests {
    private struct BookingFailure: Error {}

    private let recorder = RecordingHostEventRecorder()

    private var diagnostics: ProductNotificationDiagnostics {
        .recording(into: recorder)
    }

    private let productId = try! ProductId("example.dot")

    /// Counts what the store held, which the scheduler's own slot limit cannot stand in for.
    @Test func aRefusedBookingNamesTheProductAndHowManyTheStoreHeld() {
        diagnostics.refused(productId: productId, booked: 70)

        #expect(recorder.events == [expectedLimitReachedMarkerEvent(productId: "example.dot", booked: 70)])
    }

    @Test(arguments: [
        ProductNotificationDiagnostics.Reason.sweepFailed,
        .readFailed,
        .addFailed,
        .storeFailed
    ])
    func aFailedBookingNamesItsStepItsErrorAndTheBookingId(reason: ProductNotificationDiagnostics.Reason) {
        diagnostics.notScheduled(productId: productId, notificationId: 42, reason: reason, error: BookingFailure())

        #expect(
            recorder.events == [
                expectedNotScheduledMarkerEvent(
                    productId: "example.dot",
                    id: 42,
                    reason: reason.rawValue,
                    error: BookingFailure.self
                )
            ]
        )
    }

    @Test func aFailureBeforeTheBookingHadAnIdCarriesNone() {
        diagnostics.notScheduled(
            productId: productId,
            notificationId: nil,
            reason: .readFailed,
            error: BookingFailure()
        )

        #expect(
            recorder.events == [
                expectedNotScheduledMarkerEvent(
                    productId: "example.dot",
                    id: nil,
                    reason: "read_failed",
                    error: BookingFailure.self
                )
            ]
        )
    }
}
