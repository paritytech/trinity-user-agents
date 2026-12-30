import struct TrUAPIHost.ProductId
import Foundation
import FoundationExt
import IssueMonitoring
import Products
import Testing
@testable import polkadot_app

@Suite("Product notification scheduler store failures")
struct ProductNotificationSchedulerStoreFailureTests {
    private static let product = "example.dot"

    private let productId = try! ProductId(Self.product)
    private let request = ScheduledNotificationRequest(text: "Your game starts soon", deeplink: nil, scheduledAtMs: nil)
    private let center = FakeScheduledNotificationCenter()
    private let recorder = RecordingHostEventRecorder()
    private let storageFacade = StoreRefusingStorageFacade()

    private let scheduler: ProductNotificationScheduler

    init() {
        scheduler = ProductNotificationScheduler(
            storageFacade: storageFacade,
            notificationCenter: center,
            diagnostics: ProductNotificationDiagnostics.recording(into: recorder),
            applicationStateStreams: ApplicationStateStreamFactory(notificationCenter: NotificationCenter())
        )
    }

    private func notScheduled(_ id: UInt32?, reason: String, error: Any.Type) -> HostEvent {
        expectedNotScheduledMarkerEvent(productId: Self.product, id: id, reason: reason, error: error)
    }

    private func pendingIdentifiers() async -> [String] {
        await center.pendingNotificationRequests().map(\.identifier)
    }

    private func book() async throws -> UInt32 {
        try await scheduler.schedule(productId: productId, title: nil, request: request)
    }

    @Test func aRefusedStoreReadRecordsNotScheduledWithoutAnIdAndStillThrows() async throws {
        _ = try await book()
        storageFacade.refuseReads()

        await #expect(throws: StoreRefusingStorageFacade.ReadRefused.self) {
            _ = try await book()
        }

        #expect(recorder.events == [
            notScheduled(nil, reason: "sweep_failed", error: StoreRefusingStorageFacade.ReadRefused.self)
        ])
    }

    @Test func aRefusedStoreWriteLeavesNothingPending() async throws {
        storageFacade.refuseWrites()

        await #expect(throws: StoreRefusingStorageFacade.WriteRefused.self) {
            _ = try await book()
        }

        let id = try #require(center.lastAttemptedBookingId)
        #expect(await pendingIdentifiers() == [])
        #expect(recorder.events == [notScheduled(
            id,
            reason: "store_failed",
            error: StoreRefusingStorageFacade.WriteRefused.self
        )])
    }

    @Test func aFailedPruneReportsItOnceAndTheRetryBooksNormally() async throws {
        _ = try await book()
        center.losePending()
        storageFacade.refuseWrites()

        await #expect(throws: StoreRefusingStorageFacade.WriteRefused.self) {
            _ = try await book()
        }
        storageFacade.allowWrites()
        let nextId = try await book()

        #expect(await pendingIdentifiers().count == 1)
        #expect(center.lastAttemptedBookingId == nextId)
        #expect(
            recorder.events == [
                notScheduled(nil, reason: "sweep_failed", error: StoreRefusingStorageFacade.WriteRefused.self)
            ]
        )
    }

    @Test func aCancelTakesTheBookingOffTheScreenWhenTheStoreFails() async throws {
        let id = try await book()
        storageFacade.refuseReads()

        await #expect(throws: StoreRefusingStorageFacade.ReadRefused.self) {
            try await scheduler.cancel(productId: productId, notificationId: id)
        }

        #expect(await pendingIdentifiers() == [])
    }

    @Test func aStoreThatFailsAfterTheSweepRecordsReadFailed() async throws {
        _ = try await book()
        storageFacade.refuseReads(after: 1)

        await #expect(throws: StoreRefusingStorageFacade.ReadRefused.self) {
            _ = try await book()
        }

        #expect(recorder.events == [
            notScheduled(nil, reason: "read_failed", error: StoreRefusingStorageFacade.ReadRefused.self)
        ])
    }

    @Test func aCancelWhoseDeleteFailsRecordsNothing() async throws {
        let id = try await book()
        storageFacade.refuseWrites()

        await #expect(throws: StoreRefusingStorageFacade.WriteRefused.self) {
            try await scheduler.cancel(productId: productId, notificationId: id)
        }

        #expect(recorder.events == [])
    }

    @Test(arguments: [true, false])
    func aBookingWhoseDeleteFailsStaysCancelled(cancelsAll: Bool) async throws {
        let inAnHour = UInt64(Date(timeIntervalSinceNow: .secondsInHour).timeIntervalSince1970.milliseconds)
        let id = try await scheduler.schedule(
            productId: productId,
            title: nil,
            request: .init(text: "Your game starts soon", deeplink: nil, scheduledAtMs: inAnHour)
        )
        storageFacade.refuseWrites()
        await #expect(throws: StoreRefusingStorageFacade.WriteRefused.self) {
            if cancelsAll {
                try await scheduler.cancelAll(forProductId: productId)
            } else {
                try await scheduler.cancel(productId: productId, notificationId: id)
            }
        }
        storageFacade.allowWrites()

        let next = try await ScheduledNotificationEntry(productId: productId, notificationId: book())

        #expect(await pendingIdentifiers() == [next.unIdentifier])
    }

    @Test func aCancelAllWhoseDeleteFailsTakesTheBookingOffTheScreenAndRecordsNothing() async throws {
        _ = try await book()
        storageFacade.refuseWrites()

        await #expect(throws: StoreRefusingStorageFacade.WriteRefused.self) {
            try await scheduler.cancelAll(forProductId: productId)
        }

        #expect(await pendingIdentifiers() == [])
        #expect(recorder.events == [])
    }
}
