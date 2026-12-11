import Foundation
import ExtrinsicService
import SubstrateSdk
import SubstrateStorageQuery
import Operation_iOS
import ChainRegistry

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
    /// Submits and watches transactions on `chain` that need `required`.
    func createMonitorFactory(
        chain: ChainProtocol,
        requiring required: RequiredTransactionExtensions
    ) throws -> ExtrinsicSubmitMonitorFactoryProtocol {
        let statusService = try createStatusService(chain: chain)

        let factories = ExtrinsicToolsByVersion<ExtrinsicSubmitMonitorFactoryProtocol>(
            chainId: chain.chainId,
            required: required,
            versionProvider: versionProvider
        ) { [extrinsicServiceFactory, operationQueue, logger] extrinsicVersion in
            try ExtrinsicSubmissionMonitorFactory(
                submissionService: extrinsicServiceFactory.createExtrinsicService(
                    chain: chain,
                    extrinsicVersion: extrinsicVersion,
                    submitter: nil
                ),
                statusService: statusService,
                operationQueue: operationQueue,
                logger: logger
            )
        }

        return VersionResolvingMonitorFactory(factories: factories, operationQueue: operationQueue)
    }

    /// Builds transactions on `chain` that need `required` up front, for a caller that needs the built
    /// model before submission.
    func createOperationFactory(
        chain: ChainProtocol,
        requiring required: RequiredTransactionExtensions
    ) throws -> ExtrinsicOperationFactoryProtocol {
        let factories = ExtrinsicToolsByVersion<ExtrinsicOperationFactoryProtocol>(
            chainId: chain.chainId,
            required: required,
            versionProvider: versionProvider
        ) { [extrinsicServiceFactory] extrinsicVersion in
            try extrinsicServiceFactory.createOperationFactory(chain: chain, extrinsicVersion: extrinsicVersion)
        }

        return try VersionResolvingOperationFactory(
            connection: chainRegistry.getConnectionOrError(for: chain.chainId),
            factories: factories,
            operationQueue: operationQueue
        )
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
