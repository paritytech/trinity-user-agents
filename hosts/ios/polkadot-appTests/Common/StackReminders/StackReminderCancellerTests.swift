import struct TrUAPIHost.ProductId
import Foundation
import Testing
import Keystore_iOS

@testable import polkadot_app

@MainActor
@Suite(.timeLimit(.minutes(1)))
struct StackReminderCancellerTests {
    private let product = try! ProductId("game.dot")
    private let startsAt = Date(timeIntervalSinceNow: 3_600)
    private let notifications = MockUserNotificationService()
    private let settings = InMemorySettingsManager()

    @available(iOS 26.1, *)
    @Test("changing stacks cancels the alarms, the notifications and the old stack's game reminders")
    func changingStacks() async throws {
        let alarms = MockGameAlarmManager()
        try await alarms.scheduleGameAlarm(id: UUID(), at: startsAt, playIntent: GameAlarmPlayIntent())
        try await alarms.scheduleGameAlarm(id: UUID(), at: startsAt, playIntent: GameAlarmPlayIntent())
        notifications.simulateScheduled("product_game_start.game.dot", "product:game.dot:1")
        let old = makeCenter(on: .imported)
        let new = makeCenter(on: .bundled)
        await old.schedule(productId: product, startsAt: startsAt, addCalendarEvent: false)
        await new.schedule(productId: product, startsAt: startsAt, addCalendarEvent: false)

        makeCanceller(alarms: alarms).cancelReminders(of: .imported, switchingTo: .bundled)

        #expect(try alarms.alarmIds() == [])
        #expect(notifications.scheduledIdentifiers == [])
        #expect(old.slots == [])
        #expect(new.slots.map(\.productId) == [product])
    }

    @available(iOS 26.1, *)
    @Test("an alarm that cannot be cancelled does not keep the others")
    func failingToCancelAnAlarm() async throws {
        let alarms = MockGameAlarmManager()
        let refused = UUID()
        alarms.refusedCancel = refused
        try await alarms.scheduleGameAlarm(id: refused, at: startsAt, playIntent: GameAlarmPlayIntent())
        try await alarms.scheduleGameAlarm(id: UUID(), at: startsAt, playIntent: GameAlarmPlayIntent())

        makeCanceller(alarms: alarms).cancelAll()

        #expect(try alarms.alarmIds() == [refused])
    }

    /// Every launch asks this, and most run the same stack as the one before.
    @available(iOS 26.1, *)
    @Test("staying on a stack keeps its reminders")
    func stayingOnAStack() async throws {
        let alarms = MockGameAlarmManager()
        try await alarms.scheduleGameAlarm(id: UUID(), at: startsAt, playIntent: GameAlarmPlayIntent())
        notifications.simulateScheduled("reminder")
        let center = makeCenter(on: .imported)
        await center.schedule(productId: product, startsAt: startsAt, addCalendarEvent: false)

        makeCanceller(alarms: alarms).cancelReminders(of: .imported, switchingTo: .imported)

        #expect(try alarms.alarmIds().count == 1)
        #expect(notifications.scheduledIdentifiers == ["reminder"])
        #expect(center.slots.map(\.productId) == [product])
    }

    /// The product asks for the same start again once the app is back on its stack.
    @Test("a cancelled game notification can be set again for the same start")
    func settingTheSameReminderAgain() async throws {
        let services = ProductGameReminderServicesFactory(
            settingsManager: settings,
            localNotificationService: notifications
        )
        services.makeNotification(for: product).scheduleReminder(gameDate: startsAt, productId: product)
        try await waitForSchedule(1)
        makeCanceller().cancelReminders(of: .bundled, switchingTo: .imported)

        services.makeNotification(for: product).scheduleReminder(gameDate: startsAt, productId: product)

        try await waitForSchedule(2)
        #expect(notifications.scheduledIdentifiers == ["product_game_start.game.dot"])
    }
}

private extension StackReminderCancellerTests {
    func makeCanceller(alarms: AlarmCancelling? = nil) -> StackReminderCanceller {
        StackReminderCanceller(
            notificationService: notifications,
            alarms: alarms,
            settings: settings,
            logger: StubLogger()
        )
    }

    func makeCenter(on stack: StackStorage) -> ProductGameReminderCenter {
        GameReminderCenterFakes.makeCenter(
            now: startsAt.addingTimeInterval(-3_600),
            settings: StackSettingsManager(settingsManager: settings, stack: stack)
        ).center
    }

    func waitForSchedule(_ count: Int) async throws {
        while notifications.scheduledContents.count < count {
            try Task.checkCancellation()
            await Task.yield()
        }
    }
}
