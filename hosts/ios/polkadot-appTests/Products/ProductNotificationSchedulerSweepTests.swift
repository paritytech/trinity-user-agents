import struct TrUAPIHost.ProductId
import Foundation
import FoundationExt
import IssueMonitoring
import Products
import Testing
import UIKit
import UserNotifications
@testable import polkadot_app

@Suite("Product notification scheduler sweep")
struct ProductNotificationSchedulerSweepTests {
    private static let product = "example.dot"

    private let productId = try! ProductId(Self.product)
    private let request = ScheduledNotificationRequest(text: "Your game starts soon", deeplink: nil, scheduledAtMs: nil)
    private let center = HoldingNotificationCenter()
    private let recorder = RecordingHostEventRecorder()
    private let applicationEvents = NotificationCenter()
    private let inAnHour = UInt64(Date(timeIntervalSinceNow: .secondsInHour).timeIntervalSince1970.milliseconds)

    private let scheduler: ProductNotificationScheduler

    init() {
        scheduler = ProductNotificationScheduler(
            storageFacade: UserDataStorageTestFacade(),
            notificationCenter: center,
            diagnostics: ProductNotificationDiagnostics.recording(into: recorder),
            applicationStateStreams: ApplicationStateStreamFactory(notificationCenter: applicationEvents)
        )
    }

    private func pendingIdentifiers() async -> [String] {
        await center.inner.pendingNotificationRequests().map(\.identifier)
    }

    private func book() async throws -> UInt32 {
        try await scheduler.schedule(productId: productId, title: nil, request: request)
    }

    private func book(atMs scheduledAtMs: UInt64?) async throws -> UInt32 {
        try await scheduler.schedule(
            productId: productId,
            title: "Daily Dollar",
            request: .init(text: "Your card is ready", deeplink: "example.dot/card", scheduledAtMs: scheduledAtMs)
        )
    }

    /// Every cancel sweeps first, and this one has nothing to cancel.
    private func sweep() async throws {
        try await scheduler.cancel(productId: productId, notificationId: 7)
    }

    private func bookInBackground() -> Task<UInt32, any Error> {
        Task { [scheduler, productId, request] in
            try await scheduler.schedule(productId: productId, title: nil, request: request)
        }
    }

    @Test func startSweepsAndSoDoesEveryLaterActivation() async throws {
        _ = try await book()
        let afterBooking = center.sweeps

        await scheduler.start()
        try await center.waitUntilSweeps(afterBooking + 1)

        applicationEvents.post(name: UIApplication.didBecomeActiveNotification, object: nil)
        try await center.waitUntilSweeps(afterBooking + 2)
    }

    @Test func anActivationSweepWaitsForTheSweepOfABooking() async throws {
        _ = try await book()
        center.inner.losePending()
        center.holdNextPendingRead()

        let booking = bookInBackground()
        try await center.waitUntilHeld()
        await scheduler.start()
        let overlapped = try await center.anotherCallArrives()
        center.release()
        _ = try await booking.value

        #expect(!overlapped)
    }

    @Test func aCancelWaitsForTheSweepOfABooking() async throws {
        let id = try await book()

        center.holdNextPendingRead()
        let booking = bookInBackground()
        try await center.waitUntilHeld()
        let cancelling = Task { [scheduler, productId] in
            try await scheduler.cancel(productId: productId, notificationId: id)
        }
        let overlapped = try await center.anotherCallArrives()
        center.release()
        _ = try await booking.value
        try await cancelling.value

        #expect(!overlapped)
    }

    @Test func aWithdrawnBookingLeavesNothingPending() async throws {
        let keptId = try await book()
        center.holdNextPendingRead()
        let withdrawn = bookInBackground()
        try await center.waitUntilHeld()

        withdrawn.cancel()
        center.release()

        await #expect(throws: CancellationError.self) {
            _ = try await withdrawn.value
        }
        let kept = ScheduledNotificationEntry(productId: productId, notificationId: keptId)
        #expect(await pendingIdentifiers() == [kept.unIdentifier])
    }

    /// Changing stacks cancels every notification of the app, and the bookings stay in the stack's store.
    @Test func aBookingLostBeforeItsTimeIsSetAgain() async throws {
        _ = try await book(atMs: inAnHour)
        let booked = try #require(await center.inner.pendingNotificationRequests().first)
        center.inner.losePending()

        try await sweep()

        let pending = await center.inner.pendingNotificationRequests()
        #expect(pending.map(\.identifier) == [booked.identifier])
        #expect(pending.map(\.content) == [booked.content])
        let delay = try #require(pending.first?.trigger as? UNTimeIntervalNotificationTrigger).timeInterval
        #expect(abs(delay - .secondsInHour) < .secondsInMinute)
    }

    @Test(arguments: [nil, 0, 1])
    func aBookingLostAfterItsTimeIsNotSetAgain(scheduledAtMs: UInt64?) async throws {
        _ = try await book(atMs: scheduledAtMs)
        center.inner.losePending()

        try await sweep()

        #expect(await pendingIdentifiers() == [])
    }

    @Test func aBookingThatCannotBeSetAgainStopsNoOtherAndIsTriedAtTheNextSweep() async throws {
        let lostId = try await book(atMs: inAnHour)
        center.inner.losePending()
        center.inner.refuseNextAdd()
        let nextId = try await book(atMs: inAnHour)

        try await sweep()

        let expected = [nextId, lostId].map {
            ScheduledNotificationEntry(productId: productId, notificationId: $0).unIdentifier
        }
        #expect(await pendingIdentifiers() == expected)
    }

    @Test func aCancelledBookingIsNotSetAgain() async throws {
        let cancelledId = try await book(atMs: inAnHour)
        let keptId = try await book(atMs: inAnHour)
        try await scheduler.cancel(productId: productId, notificationId: cancelledId)
        center.inner.losePending()

        try await sweep()

        let kept = ScheduledNotificationEntry(productId: productId, notificationId: keptId)
        #expect(await pendingIdentifiers() == [kept.unIdentifier])

        try await scheduler.cancelAll(forProductId: productId)
        try await sweep()

        #expect(await pendingIdentifiers() == [])
    }

    @Test func aCancelOfAnUnknownBookingDoesNothingAndThrowsNothing() async throws {
        _ = try await book()

        try await scheduler.cancel(productId: productId, notificationId: 7)

        #expect(await pendingIdentifiers().count == 1)
    }
}

/// Holds one read of the wrapped center open, so a test can run other work inside that suspension.
private final class HoldingNotificationCenter: ScheduledNotificationCentering, @unchecked Sendable {
    let inner = FakeScheduledNotificationCenter()

    private let lock = NSLock()
    private var holdsPendingRead = false
    private var hasArrived = false
    private var waitingRead: CheckedContinuation<Void, Never>?
    private var otherCallArrived = false
    private var pendingReads = 0

    func holdNextPendingRead() {
        lock.withLock { holdsPendingRead = true }
    }

    func waitUntilHeld() async throws {
        try await waitUntil { hasArrived }
    }

    /// How many sweeps have read the pending list, which is a sweep's first act.
    var sweeps: Int {
        lock.withLock { pendingReads }
    }

    func waitUntilSweeps(_ count: Int) async throws {
        try await waitUntil { pendingReads >= count }
    }

    /// Whether a call reaches the center during the hold. Only work that should have waited can, so a regression
    /// answers at once and correct code runs out the bound, which it passes however slow the machine is.
    func anotherCallArrives(within bound: Duration = .seconds(1)) async throws -> Bool {
        let deadline = ContinuousClock.now + bound
        while ContinuousClock.now < deadline {
            guard !lock.withLock({ otherCallArrived }) else {
                return true
            }
            try await Task.sleep(for: .milliseconds(5))
        }
        return false
    }

    func release() {
        lock.withLock {
            let read = waitingRead
            waitingRead = nil
            return read
        }?.resume()
    }

    func add(_ request: UNNotificationRequest) async throws {
        noteCall()
        try await inner.add(request)
    }

    func pendingNotificationRequests() async -> [UNNotificationRequest] {
        noteCall()
        lock.withLock { pendingReads += 1 }
        await holdIfAsked()
        return await inner.pendingNotificationRequests()
    }

    func removePendingNotificationRequests(withIdentifiers identifiers: [String]) {
        inner.removePendingNotificationRequests(withIdentifiers: identifiers)
        noteCall()
    }

    private func waitUntil(_ condition: () -> Bool) async throws {
        for _ in 0 ..< 500 where !lock.withLock(condition) {
            try await Task.sleep(for: .milliseconds(10))
        }
        let conditionHolds = lock.withLock(condition)
        try #require(conditionHolds)
    }

    private func noteCall() {
        lock.withLock {
            if waitingRead != nil {
                otherCallArrived = true
            }
        }
    }

    private func holdIfAsked() async {
        guard lock.withLock({ holdsPendingRead }) else {
            return
        }
        await withCheckedContinuation { continuation in
            lock.withLock {
                holdsPendingRead = false
                hasArrived = true
                waitingRead = continuation
            }
        }
    }
}
