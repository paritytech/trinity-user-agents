import Foundation
import ExtrinsicService
import SubstrateSdk
import SubstrateStorageQuery
import Operation_iOS
import ChainRegistry
import TrUAPIHost

final class ExtrinsicSubmissionMonitorFacade {
    let chainRegistry: ChainRegistryProtocol
    let operationQueue: OperationQueue
    let extrinsicServiceFactory: ExtrinsicServiceCreating
    let versionProvider: ExtrinsicVersionProviding
    let logger: LoggerProtocol

    init(
        extrinsicServiceFactory: ExtrinsicServiceCreating,
        versionProvider: ExtrinsicVersionProviding,
        chainRegistry: ChainRegistryProtocol,
        operationQueue: OperationQueue,
        logger: LoggerProtocol
    ) {
        self.chainRegistry = chainRegistry
        self.extrinsicServiceFactory = extrinsicServiceFactory
        self.versionProvider = versionProvider
        self.operationQueue = operationQueue
        self.logger = logger
    }

    convenience init(
        chainRegistry: ChainRegistryProtocol,
        substrateStorageFacade: StorageFacadeProtocol,
        operationQueue: OperationQueue,
        logger: LoggerProtocol = Logger.shared
    ) {
        self.init(
            extrinsicServiceFactory: ExtrinsicServiceFactory(
                chainRegistry: chainRegistry,
                substrateStorageFacade: substrateStorageFacade,
                customFeeEstimator: NoCustomFeeEstimatorFactory(),
                transactionExtensionFactory: CompoundTxExtensionFactory(),
                operationQueue: operationQueue,
                logger: logger
            ),
            versionProvider: ExtrinsicVersionProvider(
                chainRegistry: chainRegistry,
                substrateStorageFacade: substrateStorageFacade
            ),
            chainRegistry: chainRegistry,
            operationQueue: operationQueue,
            logger: logger
        )
    }
}

extension ExtrinsicSubmissionMonitorFacade {
    func createMonitorFactory(
        chain: ChainProtocol,
        building transaction: HostTransaction
    ) throws -> ExtrinsicSubmitMonitorFactoryProtocol {
        let factories = try ExtrinsicToolsByVersion(
            chainId: chain.chainId,
            transaction: transaction,
            versionProvider: versionProvider,
            toolsMaker: monitorFactoryMaker(chain: chain)
        )

        return VersionResolvingMonitorFactory(factories: factories)
    }

    func monitorFactoryMaker(chain: ChainProtocol) throws -> ExtrinsicMonitorFactoryMaker {
        try ExtrinsicMonitorFactoryMaker(
            chain: chain,
            extrinsicServiceFactory: extrinsicServiceFactory,
            statusService: createStatusService(chain: chain),
            operationQueue: operationQueue,
            logger: logger
        )
    }

    /// The factory keeps the version the runtime takes now. A runtime upgrade can change that version, so ask
    /// for a new factory for every build.
    func createOperationFactory(
        chain: ChainProtocol,
        building transaction: HostTransaction
    ) async throws -> ExtrinsicOperationFactoryProtocol {
        let extrinsicVersion = try await versionProvider.getExtrinsicVersion(
            for: chain.chainId,
            building: transaction
        )
        return try createOperationFactory(chain: chain, extrinsicVersion: extrinsicVersion)
    }

    func createOperationFactory(
        chain: ChainProtocol,
        extrinsicVersion: Extrinsic.Version
    ) throws -> ExtrinsicOperationFactoryProtocol {
        try extrinsicServiceFactory.createOperationFactory(chain: chain, extrinsicVersion: extrinsicVersion)
    }

    /// The fork-protected submitter (pre-submission validation + resubmit-on-fork). `trackingTill`
    /// controls how far the watch follows: `.inBlock` completes on inclusion, `.finalized` keeps
    /// tracking until the block is finalized (used by Coinage's durability tracker).
    func makeForkProtectedSubmitter(
        chain: ChainProtocol,
        trackingTill: ExtrinsicTrackingTill,
        extrinsicVersion: Extrinsic.Version
    ) throws -> ExtrinsicSubmitting {
        try extrinsicServiceFactory.makeForkProtectedSubmitter(
            chain: chain,
            trackingTill: trackingTill,
            extrinsicVersion: extrinsicVersion
        )
    }
}

private extension ExtrinsicSubmissionMonitorFacade {
    func createStatusService(chain: ChainProtocol) throws -> ExtrinsicStatusServiceProtocol {
        let connection = try chainRegistry.getConnectionOrError(for: chain.chainId)
        let runtimeProvider = try chainRegistry.getRuntimeProviderOrError(for: chain.chainId)

        return ExtrinsicStatusService(
            connection: connection,
            runtimeProvider: runtimeProvider,
            eventsQueryFactory: BlockEventsQueryFactory(
                operationQueue: operationQueue,
                eventsRepository: SubstrateEventsRepository(),
                storageRequestFactory: StorageRequestFactory(
                    remoteFactory: StorageKeyFactory(),
                    operationManager: OperationManager(operationQueue: operationQueue)
                ),
                logger: logger
            )
        )
    }
}
