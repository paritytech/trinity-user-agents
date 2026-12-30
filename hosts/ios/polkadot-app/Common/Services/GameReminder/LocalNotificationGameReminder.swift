import struct TrUAPIHost.ProductId
import Foundation
import UserNotifications
import Products
import Individuality

final class LocalNotificationGameReminder {
    private let localNotificationService: UserNotificationServicing
    private let keys: GameReminderStorageKeys
    private let logger: LoggerProtocol

    init(
        localNotificationService: UserNotificationServicing,
        keys: GameReminderStorageKeys,
        logger: LoggerProtocol = Logger.shared
    ) {
        self.localNotificationService = localNotificationService
        self.keys = keys
        self.logger = logger
    }
}

extension LocalNotificationGameReminder: GameStartReminderServicing {
    func scheduleReminder(gameDate: Date, productId: ProductId) {
        localNotificationService.notificationAccessStatus { status in
            guard status == .allowed else {
                return
            }
            self.performScheduleReminder(gameDate: gameDate, productId: productId)
        }
    }

    func cancelReminder() {
        localNotificationService.cancelScheduledNotifications(withIdentifiers: [keys.notificationIdentifier])
    }
}

private extension LocalNotificationGameReminder {
    func performScheduleReminder(gameDate: Date, productId: ProductId) {
        cancelReminder()

        guard gameDate > Date() else {
            logger.debug("fire date is in the past, skipping")
            return
        }

        localNotificationService.scheduleNotification(
            withIdentifier: keys.notificationIdentifier,
            content: makeContent(productId: productId),
            after: gameDate.timeIntervalSince(Date())
        ) { [logger] error in
            logger.debug("gameStart scheduled with error: \(String(describing: error))")
        }
    }

    func makeContent(productId: ProductId) -> UNNotificationContent {
        let content = UNMutableNotificationContent()
        content.title = String(localized: .Notification.gameNotificationGameStartTitle)
        content.body = String(localized: .Notification.gameNotificationGameStartBody)
        // An ordinary notification: the core asks for this one when no alarm may ring.
        content.sound = .default
        // PushRouteBuilder opens a scheme-less product deeplink as https://<productId>.
        content.userInfo = [
            PushNotificationKeys.pushSource: PushNotificationSource.products.rawValue,
            PushNotificationKeys.deeplink: productId.rawValue
        ]
        return content
    }
}
