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
        var ids: [UInt32] = []
        for _ in 0 ..< Self.slotLimit {
            let id = try await scheduler.schedule(productId: productId, title: nil, request: request)
            ids.append(id)
        }

        let error = await #expect(throws: ProductNativeApiError.self) {
            _ = try await scheduler.schedule(productId: productId, title: nil, request: request)
        }

        #expect(error?.localizedDescription == ProductNativeApiError.scheduleLimitReached.localizedDescription)
        #expect(ids.count == Self.slotLimit)
        #expect(recorder.events == [expectedLimitReachedMarkerEvent(productId: Self.product, booked: Self.slotLimit)])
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

    @Test func aBookingThatLeftTheSystemIsSweptAndRecordsNothing() async throws {
        _ = try await scheduler.schedule(productId: productId, title: nil, request: request)
        center.losePending()

        _ = try await scheduler.schedule(productId: productId, title: nil, request: request)

        #expect(await center.pendingNotificationRequests().count == 1)
        #expect(recorder.events == [])
    }
}
