import struct TrUAPIHost.ProductId
import Foundation
import Operation_iOS

struct ScheduledNotificationEntry: Equatable {
    static let unIdentifierPrefix = "product:"

    let productId: ProductId
    let notificationId: UInt32

    var unIdentifier: String {
        "\(Self.unIdentifierPrefix)\(productId):\(notificationId)"
    }
}

extension ScheduledNotificationEntry: Operation_iOS.Identifiable {
    var identifier: String {
        "\(productId):\(notificationId)"
    }
}
