import Foundation
@testable import polkadot_app

final class MockReminderPermissionAsker: ReminderPermissionAsking, @unchecked Sendable {
    enum Ask: Equatable {
        case alarm
        case notifications
        case calendar
    }

    /// False stands for iOS below 26.1, where AlarmKit has no alarm to ask for.
    var alarmAvailable = true
    var alarmAllowed = false
    var notificationsAllowed = false
    var calendarAllowed = true
    private(set) var asked: [Ask] = []

    func alarmIsAvailable() -> Bool {
        alarmAvailable
    }

    func askAlarm() async -> Bool {
        asked.append(.alarm)
        return alarmAllowed
    }

    func askNotifications() async -> Bool {
        asked.append(.notifications)
        return notificationsAllowed
    }

    func askCalendar() async -> Bool {
        asked.append(.calendar)
        return calendarAllowed
    }
}
