import Foundation
import UserNotifications
@testable import polkadot_app

final class MockUserNotificationService: UserNotificationServicing, @unchecked Sendable {
    var accessStatus: NotificationAccessStatus = .allowed
    /// False for notifications iOS authorizes with both Banners and Sounds off.
    var canAlertOrSound = true
    var scheduleError: Error?
    /// One element for each scheduled notification.
    let schedules = AsyncStream<Void>.makeStream()
    private(set) var scheduledIdentifiers: [String] = []
    private(set) var scheduledContents: [UNNotificationContent] = []

    func simulateScheduled(_ identifiers: String...) {
        scheduledIdentifiers += identifiers
    }

    func notificationAccessStatus() async -> NotificationAccessStatus {
        accessStatus
    }

    func notificationsCanAlertOrSound() async -> Bool {
        canAlertOrSound
    }

    func requestNotificationsAuthorization(completion: ((Bool) -> Void)?) {
        completion?(accessStatus == .allowed)
    }

    func scheduleNotification(
        withIdentifier identifier: String,
        content: UNNotificationContent,
        after _: TimeInterval,
        completion: ((Error?) -> Void)?
    ) {
        scheduledIdentifiers.append(identifier)
        scheduledContents.append(content)
        schedules.continuation.yield()
        completion?(scheduleError)
    }

    func cancelScheduledNotifications(withIdentifiers _: [String]) {}

    func isNotificationScheduled(withIdentifier identifier: String, completion: @escaping (Bool) -> Void) {
        completion(scheduledIdentifiers.contains(identifier))
    }

    func deliveredNotifications() async -> [UNNotification] {
        []
    }

    func removeDeliveredNotifications(withIdentifiers _: [String]) {}

    func removeAllNotifications() {
        scheduledIdentifiers = []
    }

    func setBadge(_: Int) async {}
}
