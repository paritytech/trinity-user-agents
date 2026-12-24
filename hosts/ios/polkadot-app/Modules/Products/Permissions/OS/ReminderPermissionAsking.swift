import Foundation

/// OS authorizations a product's game reminder is delivered through. Each ask prompts only when
/// the user was never asked, and otherwise answers the standing decision.
protocol ReminderPermissionAsking: Sendable {
    /// Whether the OS has AlarmKit alarms to ask for, which it does from iOS 26.1.
    func alarmIsAvailable() -> Bool

    /// Whether an AlarmKit alarm may ring; always false below iOS 26.1.
    func askAlarm() async -> Bool

    /// Whether a notification may show a banner or play a sound, which an authorization alone
    /// does not promise.
    func askNotifications() async -> Bool

    /// Whether the game may be written to the calendar.
    func askCalendar() async -> Bool
}
