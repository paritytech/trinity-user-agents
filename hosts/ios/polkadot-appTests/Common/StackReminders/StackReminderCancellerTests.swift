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
    @Test("changing stacks cancels the alarms and the notifications")
    func changingStacks() async throws {
        let alarms = MockGameAlarmManager()
        try await alarms.scheduleGameAlarm(id: UUID(), at: startsAt, playIntent: GameAlarmPlayIntent())
        try await alarms.scheduleGameAlarm(id: UUID(), at: startsAt, playIntent: GameAlarmPlayIntent())
        notifications.simulateScheduled("product_game_start.game.dot", "product:game.dot:1")

        StackReminderCanceller(notifications: notifications, alarms: alarms)
            .cancelReminders(of: .imported, switchingTo: .bundled)

        #expect(try alarms.alarmIds() == [])
        #expect(notifications.scheduledIdentifiers == [])
    }

    @available(iOS 26.1, *)
    @Test("an alarm that cannot be cancelled does not keep the others")
    func failingToCancelAnAlarm() async throws {
        let alarms = MockGameAlarmManager()
        let refused = UUID()
        alarms.refusedCancel = refused
        try await alarms.scheduleGameAlarm(id: refused, at: startsAt, playIntent: GameAlarmPlayIntent())
        try await alarms.scheduleGameAlarm(id: UUID(), at: startsAt, playIntent: GameAlarmPlayIntent())

        StackReminderCanceller(notifications: notifications, alarms: alarms)
            .cancelAll()

        #expect(try alarms.alarmIds() == [refused])
    }

    /// Every launch asks this, and most run the same stack as the one before.
    @available(iOS 26.1, *)
    @Test("staying on a stack keeps its reminders")
    func stayingOnAStack() async throws {
        let alarms = MockGameAlarmManager()
        try await alarms.scheduleGameAlarm(id: UUID(), at: startsAt, playIntent: GameAlarmPlayIntent())
        notifications.simulateScheduled("reminder")

        StackReminderCanceller(notifications: notifications, alarms: alarms)
            .cancelReminders(of: .imported, switchingTo: .imported)

        #expect(try alarms.alarmIds().count == 1)
        #expect(notifications.scheduledIdentifiers == ["reminder"])
    }

    /// The app sets it again once it is back on the reminder's stack.
    @Test("a cancelled game notification can be set again for the same start")
    func settingTheSameReminderAgain() async {
        var schedules = notifications.schedules.stream.makeAsyncIterator()
        let services = ProductGameReminderServicesFactory(
            settingsManager: settings,
            localNotificationService: notifications
        )
        services.makeNotification(for: product).scheduleReminder(gameDate: startsAt, productId: product)
        await schedules.next()
        StackReminderCanceller(notifications: notifications)
            .cancelReminders(of: .bundled, switchingTo: .imported)

        services.makeNotification(for: product).scheduleReminder(gameDate: startsAt, productId: product)

        await schedules.next()
        #expect(notifications.scheduledIdentifiers == ["product_game_start.game.dot"])
    }

    /// The reminder skips a start it has already set, unless its alarm is gone.
    @available(iOS 26.1, *)
    @Test("a cancelled alarm can be set again for the same start")
    func settingTheSameAlarmAgain() async throws {
        let alarms = MockGameAlarmManager()
        var schedules = alarms.schedules.stream.makeAsyncIterator()
        let reminder = AlarmKitGameReminder(
            alarmManger: alarms,
            settingsManager: settings,
            keys: .product(product)
        )
        reminder.scheduleReminder(gameDate: startsAt, productId: product)
        await schedules.next()
        StackReminderCanceller(notifications: notifications, alarms: alarms)
            .cancelReminders(of: .bundled, switchingTo: .imported)

        reminder.scheduleReminder(gameDate: startsAt, productId: product)

        await schedules.next()
        #expect(try alarms.alarmIds().count == 1)
        #expect(alarms.scheduled.map(\.date) == [startsAt, startsAt])
    }
}
