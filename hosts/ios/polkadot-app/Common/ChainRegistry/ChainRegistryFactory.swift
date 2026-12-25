import Foundation
import Foundation_iOS
import Operation_iOS
import ChainRegistry
import EventCenter
import SubstrateSdk
import Keystore_iOS

enum ChainRegistryFactory {
    /// - Parameter settings: Where the registry keeps the cache keys of the stack's chains, which describe the caches in
    ///   `repositoryFacade`.
    static func createDefaultRegistry(
        from repositoryFacade: StorageFacadeProtocol = SubstrateDataStorageFacade.shared,
        settings: SettingsManagerProtocol = SettingsManager.shared
    ) -> (registry: ChainRegistryProtocol, chainSync: ChainSyncService) {
        let runtimeMetadataRepository: CoreDataRepository<RuntimeMetadataItem, CDRuntimeMetadataItem> =
            repositoryFacade.createRepository()

        let runtimeSyncService = RuntimeSyncService(
            repository: AnyDataProviderRepository(runtimeMetadataRepository),
            runtimeFetchFactory: RuntimeFetchOperationFactory(operationQueue: OperationManagerFacade.runtimeSyncQueue),
            runtimeLocalMigrator: RuntimeLocalMigrator.createLatest(),
            eventCenter: EventCenter.shared,
            operationQueue: OperationManagerFacade.runtimeSyncQueue,
            logger: Logger.shared
        )

        let runtimeProviderFactory = RuntimeProviderFactory(
            repository: AnyDataProviderRepository(runtimeMetadataRepository),
            signedExtensionCodersFactory: CompoundTxExtensionFactory(),
            eventCenter: EventCenter.shared,
            operationQueue: OperationManagerFacade.runtimeSyncQueue,
            logger: Logger.shared
        )

        let runtimeProviderPool = RuntimeProviderPool(runtimeProviderFactory: runtimeProviderFactory)

        let connectionPool = ConnectionPool(
            connectionFactory: ConnectionFactory(
                apiKeysProvider: ConnectionApiKeysProvider.shared,
                logger: Logger.shared,
                operationQueue: OperationManagerFacade.runtimeSyncQueue,
                reachabilityManager: ReachabilityManager.shared
            ),
            applicationHandler: ApplicationHandler()
        )

        let mapper = ChainModelMapper()
        let chainRepository: CoreDataRepository<ChainModel, CDChain> =
            repositoryFacade.createRepository(mapper: AnyCoreDataMapper(mapper))

        let chainProvider = createChainProvider(from: repositoryFacade, chainRepository: chainRepository)

        let chainSyncService = ChainSyncService(
            chainsSource: createStackChainsSource(),
            chainConverter: ChainModelConverter(),
            repository: AnyDataProviderRepository(chainRepository),
            runtimeSyncService: runtimeSyncService,
            settings: settings,
            eventCenter: EventCenter.shared,
            operationQueue: OperationManagerFacade.runtimeSyncQueue,
            logger: Logger.shared
        )

        let specVersionSubscriptionFactory = SpecVersionSubscriptionFactory(
            runtimeSyncService: runtimeSyncService,
            logger: Logger.shared
        )

        let registry = ChainRegistry(
            runtimeProviderPool: runtimeProviderPool,
            connectionPool: connectionPool,
            chainSyncService: chainSyncService,
            runtimeSyncService: runtimeSyncService,
            chainProvider: chainProvider,
            specVersionSubscriptionFactory: specVersionSubscriptionFactory,
            logger: Logger.shared
        )
        return (registry, chainSyncService)
    }

    private static func createStackChainsSource() -> StackChainsSourceProtocol {
        StackChainsSource(
            launchServices: { TrUAPIBundledStack.openedServices?.services },
            chainFacts: { services in
                let directory: String?
                do {
                    directory = try TrUAPIHostRuntimeProvider.coreDatabaseDirectory()
                } catch {
                    Logger.shared.warning("[truapi] taking the chain facts from the file the build ships: \(error)")
                    directory = nil
                }
                return try services.chainFacts(
                    databaseDirectory: directory,
                    bundled: TrUAPIBundledStack.loadedChainFacts.get()
                )
            }
        )
    }

    private static func createChainProvider(
        from repositoryFacade: StorageFacadeProtocol,
        chainRepository: CoreDataRepository<ChainModel, CDChain>
    ) -> StreamableProvider<ChainModel> {
        let chainObserver = CoreDataContextObservable(
            service: repositoryFacade.databaseService,
            mapper: chainRepository.dataMapper,
            predicate: { _ in true }
        )

        chainObserver.start { error in
            if let error {
                (Logger.shared as LoggerProtocol).error("Chain database observer unexpectedly failed: \(error)")
            }
        }

        return StreamableProvider(
            source: AnyStreamableSource(EmptyStreamableSource<ChainModel>()),
            repository: AnyDataProviderRepository(chainRepository),
            observable: AnyDataProviderRepositoryObservable(chainObserver),
            operationManager: OperationManager(operationQueue: OperationManagerFacade.sharedDefaultQueue)
        )
    }
}
