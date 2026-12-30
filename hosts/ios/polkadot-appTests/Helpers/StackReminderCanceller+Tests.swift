@testable import polkadot_app

extension StackReminderCanceller {
    init(notifications: MockUserNotificationService, alarms: AlarmCancelling? = nil) {
        self.init(notificationService: notifications, alarms: alarms, logger: StubLogger())
    }
}
