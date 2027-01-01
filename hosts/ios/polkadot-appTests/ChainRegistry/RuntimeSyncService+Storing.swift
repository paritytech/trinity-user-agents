import ChainRegistry
import Foundation
import Operation_iOS

@testable import polkadot_app

extension RuntimeSyncServiceProtocol where Self == RuntimeSyncService {
    /// The real service with its metadata in `repository`. It fetches nothing while no chain is registered.
    static func storing<Repository: DataProviderRepositoryProtocol>(in repository: Repository) -> RuntimeSyncService
        where Repository.Model == RuntimeMetadataItem {
        let operationQueue = OperationManagerFacade.sharedDefaultQueue
        return RuntimeSyncService(
            repository: AnyDataProviderRepository(repository),
            runtimeFetchFactory: RuntimeFetchOperationFactory(operationQueue: operationQueue),
            runtimeLocalMigrator: RuntimeLocalMigrator.createLatest(),
            filesOperationFactory: RuntimeFilesOperationFactory(
                repository: FileRepository(),
                directoryPath: NSTemporaryDirectory()
            ),
            dataOperationFactory: DataOperationFactory(),
            eventCenter: MockEventCenter(),
            operationQueue: operationQueue
        )
    }
}
