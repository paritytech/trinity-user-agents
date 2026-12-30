import AlarmKit
import Foundation
import Keystore_iOS

/// iOS keeps alarms and notifications for the whole app, so those of one Trinity stack would go off while another runs,
/// and a tap would open the product on the wrong one.
struct StackReminderCanceller {
    private let notificationService: UserNotificationServicing
    /// Nil when AlarmKit is unavailable on this OS.
    private let alarms: AlarmCancelling?
    private let settings: SettingsManagerProtocol
    private let logger: LoggerProtocol

    init(
        notificationService: UserNotificationServicing,
        alarms: AlarmCancelling?,
        settings: SettingsManagerProtocol,
        logger: LoggerProtocol
    ) {
        self.notificationService = notificationService
        self.alarms = alarms
        self.settings = settings
        self.logger = logger
    }

    /// Cancels for good what products scheduled on `old`. Does nothing when `new` is the same stack.
    func cancelReminders(of old: StackStorage, switchingTo new: StackStorage) {
        guard old != new else { return }

        cancelAll()
        // Otherwise the game still opens at its start once the app is back on `old`.
        StackSettingsManager(settingsManager: settings, stack: old).removeValue(for: .productGameReminders)
    }

    /// Cancels every alarm and removes every notification, scheduled or shown.
    func cancelAll() {
        notificationService.removeAllNotifications()
        guard let alarms else { return }

        do {
            for id in try alarms.alarmIds() {
                cancel(id, in: alarms)
            }
        } catch {
            logger.error("Failed to list the alarms: \(error)")
        }
    }
}

extension StackReminderCanceller {
    static func makeDefault() -> StackReminderCanceller {
        var alarms: AlarmCancelling?
        if #available(iOS 26.1, *) { alarms = AlarmManager.shared }
        return StackReminderCanceller(
            notificationService: UserNotificationService.shared,
            alarms: alarms,
            settings: SettingsManager.shared,
            logger: Logger.shared
        )
    }
}

private extension StackReminderCanceller {
    /// Only logs a failure, so the other alarms are still cancelled.
    func cancel(_ id: UUID, in alarms: AlarmCancelling) {
        do {
            try alarms.cancel(id: id)
        } catch {
            logger.error("Failed to cancel an alarm: \(error)")
        }
    }
}
