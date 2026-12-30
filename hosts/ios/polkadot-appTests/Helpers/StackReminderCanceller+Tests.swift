import Keystore_iOS

@testable import polkadot_app

extension StackReminderCanceller {
    init(
        notifications: MockUserNotificationService,
        alarms: AlarmCancelling? = nil,
        settings: SettingsManagerProtocol
    ) {
        self.init(notificationService: notifications, alarms: alarms, settings: settings, logger: StubLogger())
    }
}
