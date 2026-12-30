import struct TrUAPIHost.ProductId
import Foundation
import Operation_iOS
import Products

struct ScheduledNotificationEntry: Equatable {
    static let unIdentifierPrefix = "product:"

    let productId: ProductId
    let notificationId: UInt32
    var title: String?
    /// Nil where only the identifiers are known. An entry stored without it cannot be set again.
    var request: ScheduledNotificationRequest?

    var unIdentifier: String {
        "\(Self.unIdentifierPrefix)\(productId):\(notificationId)"
    }
}

extension ScheduledNotificationEntry: Operation_iOS.Identifiable {
    var identifier: String {
        "\(productId):\(notificationId)"
    }
}
