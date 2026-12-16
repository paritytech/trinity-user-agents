import Foundation
import Testing
import UserNotifications

@testable import polkadot_app

@Suite("OSPermissionAsker game reminder notifications")
struct OSPermissionAskerReminderTests {
    /// A notification that can neither show nor sound reminds nobody, so iOS
    /// authorizing it is not enough.
    @Test(
        "notifications count as allowed only when authorized and able to show or sound",
        arguments: [
            (NotificationAccessStatus.allowed, true, true),
            (.allowed, false, false),
            (.notAllowed(denied: true), true, false)
        ]
    )
    func askNotifications(status: NotificationAccessStatus, canAlertOrSound: Bool, allowed: Bool) async {
        let notificationService = MockUserNotificationService()
        notificationService.accessStatus = status
        notificationService.canAlertOrSound = canAlertOrSound
        let asker = OSPermissionAsker(notificationService: notificationService)

        #expect(await asker.askNotifications() == allowed)
    }

    /// Banners off and Sounds off leave a reminder that neither shows nor sounds, while either one on
    /// still reaches the player.
    @Test(
        "notification settings can alert or sound only with a banner style or sounds on",
        arguments: [
            (UNNotificationSetting.enabled, UNAlertStyle.banner, UNNotificationSetting.disabled, true),
            (.enabled, .alert, .disabled, true),
            (.enabled, .none, .disabled, false),
            (.disabled, .banner, .disabled, false),
            (.enabled, .none, .enabled, true),
            (.disabled, .none, .enabled, true),
            (.notSupported, .banner, .notSupported, false)
        ]
    )
    func canAlertOrSound(
        alert: UNNotificationSetting,
        style: UNAlertStyle,
        sound: UNNotificationSetting,
        expected: Bool
    ) {
        #expect(UserNotificationService.canAlertOrSound(alert: alert, style: style, sound: sound) == expected)
    }
}
