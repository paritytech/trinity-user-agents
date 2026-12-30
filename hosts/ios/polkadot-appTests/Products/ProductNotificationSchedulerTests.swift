import struct TrUAPIHost.ProductId
import Foundation
import FoundationExt
import IssueMonitoring
import Products
import Testing
@testable import polkadot_app

@Suite("Product notification scheduler")
struct ProductNotificationSchedulerTests {
    private static let product = "example.dot"
    private static let slotLimit = 64

    private let productId = try! ProductId(Self.product)
    private let request = ScheduledNotificationRequest(
        text: "Your game starts soon",
        deeplink: "example.dot/game/7",
        scheduledAtMs: nil
    )
    private let center = FakeScheduledNotificationCenter()
    private let recorder = RecordingHostEventRecorder()
    private let applicationEvents = NotificationCenter()

    private let scheduler: ProductNotificationScheduler

    init() {
        scheduler = ProductNotificationScheduler(
            storageFacade: UserDataStorageTestFacade(),
            notificationCenter: center,
            diagnostics: ProductNotificationDiagnostics.recording(into: recorder),
            applicationStateStreams: ApplicationStateStreamFactory(notificationCenter: applicationEvents)
        )
    }

    @Test func bookingLeavesOneRequestPendingAndRecordsNothing() async throws {
        _ = try await scheduler.schedule(productId: productId, title: nil, request: request)

        #expect(await center.pendingNotificationRequests().count == 1)
        #expect(recorder.events == [])
    }

    @Test func refusedHandOverRecordsTheFailureWithItsErrorAndStillThrows() async throws {
        center.refuseAdd()

        await #expect(throws: FakeScheduledNotificationCenter.AddRefused()) {
            _ = try await scheduler.schedule(productId: productId, title: nil, request: request)
        }

        let id = try #require(center.lastAttemptedBookingId)
        #expect(
            recorder.events == [
                expectedNotScheduledMarkerEvent(
                    productId: Self.product,
                    id: id,
                    reason: "add_failed",
                    error: FakeScheduledNotificationCenter.AddRefused.self
                )
            ]
        )
    }

    @Test func bookingPastTheSlotLimitRecordsTheRefusalAndHowManyWereBooked() async throws {
        for _ in 0 ..< Self.slotLimit {
            _ = try await scheduler.schedule(productId: productId, title: nil, request: request)
        }

        let error = await #expect(throws: ProductNativeApiError.self) {
            _ = try await scheduler.schedule(productId: productId, title: nil, request: request)
        }

        #expect(error?.localizedDescription == ProductNativeApiError.scheduleLimitReached.localizedDescription)
        #expect(recorder.events == [expectedLimitReachedMarkerEvent(productId: Self.product, booked: Self.slotLimit)])
    }

    @Test func bookingsOfAnotherStackCountTowardsTheSlotLimit() async throws {
        let otherStackScheduler = ProductNotificationScheduler(
            storageFacade: UserDataStorageTestFacade(),
            notificationCenter: center,
            diagnostics: ProductNotificationDiagnostics.recording(into: recorder)
        )
        for _ in 0 ..< Self.slotLimit {
            _ = try await otherStackScheduler.schedule(productId: productId, title: nil, request: request)
        }

        let error = await #expect(throws: ProductNativeApiError.self) {
            _ = try await scheduler.schedule(productId: productId, title: nil, request: request)
        }

        #expect(error?.localizedDescription == ProductNativeApiError.scheduleLimitReached.localizedDescription)
        #expect(await center.pendingNotificationRequests().count == Self.slotLimit)
    }

    @Test func cancelTakesTheBookingOffTheScreenAndRecordsNothing() async throws {
        let id = try await scheduler.schedule(productId: productId, title: nil, request: request)

        try await scheduler.cancel(productId: productId, notificationId: id)

        #expect(await center.pendingNotificationRequests().isEmpty)
        #expect(recorder.events == [])
    }

    @Test func cancelAllTakesEveryBookingOfThatProductOffTheScreen() async throws {
        _ = try await scheduler.schedule(productId: productId, title: nil, request: request)
        _ = try await scheduler.schedule(productId: productId, title: nil, request: request)

        try await scheduler.cancelAll(forProductId: productId)

        #expect(await center.pendingNotificationRequests().isEmpty)
        #expect(recorder.events == [])
    }

    /// The sweep is what frees the slot, so a store full of bookings the system no longer
    /// holds does not lock a product out of booking another.
    @Test func sweepingBookingsTheSystemLostFreesTheirSlots() async throws {
        for _ in 0 ..< Self.slotLimit {
            _ = try await scheduler.schedule(productId: productId, title: nil, request: request)
        }
        center.losePending()

        let id = try await scheduler.schedule(productId: productId, title: nil, request: request)

        #expect(await center.pendingNotificationRequests().count == 1)
        #expect(center.lastAttemptedBookingId == id)
        #expect(recorder.events == [])
    }
}
