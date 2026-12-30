import struct TrUAPIHost.ProductId
import CoreData
import Operation_iOS
import Products

final class ScheduledNotificationMapper {
    var entityIdentifierFieldName: String {
        #keyPath(CoreDataEntity.identifier)
    }

    typealias DataProviderModel = ScheduledNotificationEntry
    typealias CoreDataEntity = CDScheduledNotification
}

extension ScheduledNotificationMapper: CoreDataMapperProtocol {
    func transform(entity: CDScheduledNotification) throws -> ScheduledNotificationEntry {
        guard let productId = entity.productId else {
            throw CoreDataMapperError.missingRequiredData(
                keyPath: #keyPath(CDScheduledNotification.productId)
            )
        }

        return try ScheduledNotificationEntry(
            productId: ProductId(productId),
            notificationId: UInt32(bitPattern: entity.notificationId),
            title: entity.title,
            request: entity.text.map {
                ScheduledNotificationRequest(
                    text: $0,
                    deeplink: entity.deeplink,
                    scheduledAtMs: UInt64(bitPattern: entity.scheduledAtMs)
                )
            }
        )
    }

    func populate(
        entity: CDScheduledNotification,
        from model: ScheduledNotificationEntry,
        using _: NSManagedObjectContext
    ) throws {
        entity.identifier = model.identifier
        entity.productId = model.productId.rawValue
        entity.notificationId = Int32(bitPattern: model.notificationId)
        entity.title = model.title
        entity.text = model.request?.text
        entity.deeplink = model.request?.deeplink
        entity.scheduledAtMs = Int64(bitPattern: model.request?.scheduledAtMs ?? 0)
    }
}
