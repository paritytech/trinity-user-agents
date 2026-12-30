import AlarmKit
import Foundation

/// iOS keeps alarms and notifications for the whole app, so those of one Trinity stack would go off while another runs,
/// and a tap would open the product on the wrong one.
struct StackReminderCanceller {
    private let notificationService: UserNotificationServicing
    /// Nil when AlarmKit is unavailable on this OS.
    private let alarms: AlarmCancelling?
    private let logger: LoggerProtocol

    init(
        notificationService: UserNotificationServicing,
        alarms: AlarmCancelling?,
        logger: LoggerProtocol
    ) {
        self.notificationService = notificationService
        self.alarms = alarms
        self.logger = logger
    }

    /// Cancels every alarm and notification, unless `new` is the same stack. `old` still stores its reminders, and
    /// ``ProductGameReminderCenter`` and ``ProductNotificationScheduler`` set them again once the app is back on it.
    func cancelReminders(of old: StackStorage, switchingTo new: StackStorage) {
        guard old != new else { return }

        cancelAll()
    }

    /// Cancels every alarm and removes every notification, scheduled or shown.
    func cancelAll() {
        notificationService.removeAllNotifications()
        guard let alarms else { return }

        do {
            for id in try alarms.alarmIds() {
                alarms.cancel(id: id, logger: logger)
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
            logger: Logger.shared
        )
    }
}
