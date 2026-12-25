import struct TrUAPIHost.ProductId
import Foundation
import Individuality
import Products

/// Separate keys let each product's reminder coexist without cancelling the others.
struct GameReminderStorageKeys {
    let alarmId: String
    let alarmFireDate: String
    let notificationDate: String
    let notificationIdentifier: String

    /// The first three are keys in a ``StackSettingsManager``. The notification center is the whole app's, so its
    /// identifier names the stack itself.
    static func product(_ productId: ProductId, stack: StackStorage = .current) -> GameReminderStorageKeys {
        GameReminderStorageKeys(
            alarmId: "productGameAlarmId.\(productId)",
            alarmFireDate: "productGameAlarmFireDate.\(productId)",
            notificationDate: "productGameStartNotificationDate.\(productId)",
            notificationIdentifier: stack.key("product_game_start.\(productId)")
        )
    }
}

/// Rings or notifies at the game's start.
protocol GameStartReminderServicing {
    func scheduleReminder(gameDate: Date, productId: ProductId)
    func cancelReminder()
}
