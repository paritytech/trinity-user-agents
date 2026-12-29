import Foundation
import Operation_iOS
import CoreData
import SubstrateSdk

final class DeviceSyncCheckpointMapper {
    var entityIdentifierFieldName: String {
        #keyPath(CoreDataEntity.identifier)
    }

    typealias DataProviderModel = Chat.DeviceSyncCheckpoint
    typealias CoreDataEntity = CDDeviceSyncCheckpoint
}

extension DeviceSyncCheckpointMapper: CoreDataMapperProtocol {
    func transform(entity: CoreDataEntity) throws -> DataProviderModel {
        guard let identifier = entity.identifier else {
            throw CoreDataMapperError.missingRequiredData(
                keyPath: #keyPath(CoreDataEntity.identifier)
            )
        }

        return try DataProviderModel(
            statementAccountId: Data(hexString: identifier),
            outgoingUpdateTime: entity.outgoingUpdateTime?.uint64Value,
            lastSyncOfferId: entity.lastSyncOfferId
        )
    }

    func populate(
        entity: CoreDataEntity,
        from model: DataProviderModel,
        using _: NSManagedObjectContext
    ) throws {
        entity.identifier = model.identifier
        entity.outgoingUpdateTime = model.outgoingUpdateTime.map { NSNumber(value: $0) }
        entity.lastSyncOfferId = model.lastSyncOfferId
    }
}
