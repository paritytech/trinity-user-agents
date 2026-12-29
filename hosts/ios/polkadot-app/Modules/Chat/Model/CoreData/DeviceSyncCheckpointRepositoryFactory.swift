import Foundation
import Operation_iOS
import CoreData

protocol DeviceSyncCheckpointRepositoryMaking {
    func createRepository(
        forFilter filter: NSPredicate?
    ) -> AnyDataProviderRepository<Chat.DeviceSyncCheckpoint>
}

final class DeviceSyncCheckpointRepositoryFactory: DeviceSyncCheckpointRepositoryMaking {
    private let storageFacade: StorageFacadeProtocol

    init(storageFacade: StorageFacadeProtocol = UserDataStorageFacade.shared) {
        self.storageFacade = storageFacade
    }

    func createRepository(
        forFilter filter: NSPredicate?
    ) -> AnyDataProviderRepository<Chat.DeviceSyncCheckpoint> {
        AnyDataProviderRepository(storageFacade.createRepository(
            filter: filter,
            sortDescriptors: [],
            mapper: AnyCoreDataMapper(DeviceSyncCheckpointMapper())
        ))
    }
}
