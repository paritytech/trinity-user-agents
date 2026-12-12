import Foundation
import Operation_iOS
import Keystore_iOS
import SubstrateSdk
import SubstrateSdkExt
import SubstrateMetadataHash
import ExtrinsicService
import ExtrinsicServiceExt
import ChainRegistry

protocol ExtrinsicServiceCreating {
    func createExtrinsicService(
        chain: ChainProtocol,
        extrinsicVersion: Extrinsic.Version,
        submitter: ExtrinsicSubmitting?
    ) throws -> ExtrinsicServiceProtocol

    func createOperationFactory(
        chain: ChainProtocol,
        extrinsicVersion: Extrinsic.Version
    ) throws -> ExtrinsicOperationFactoryProtocol

    func makeForkProtectedSubmitter(
        chain: ChainProtocol,
        trackingTill: ExtrinsicTrackingTill,
        extrinsicVersion: Extrinsic.Version
    ) throws -> ExtrinsicSubmitting
}

final class ExtrinsicServiceFactory {
    private let chainRegistry: ChainRegistryProtocol
    private let operationQueue: OperationQueue
    private let metadataHashOperationFactory: MetadataHashOperationFactoryProtocol
    private let customFeeEstimator: ExtrinsicCustomFeeEstimatingFactoryProtocol
    private let transactionExtensionFactory: ExtrinsicTransactionExtensionMaking
    private let logger: LoggerProtocol

    init(
        chainRegistry: ChainRegistryProtocol,
        substrateStorageFacade: StorageFacadeProtocol,
        customFeeEstimator: ExtrinsicCustomFeeEstimatingFactoryProtocol,
        transactionExtensionFactory: ExtrinsicTransactionExtensionMaking,
        operationQueue: OperationQueue = OperationManagerFacade.sharedDefaultQueue,
        logger: LoggerProtocol = Logger.shared
    ) {
        self.chainRegistry = chainRegistry

        let metadataItemProvider = RuntimeMetadataItemProvider(
            runtimeMetadataRepositoryFactory: RuntimeMetadataRepositoryFactory(storageFacade: substrateStorageFacade)
        )

        metadataHashOperationFactory = MetadataHashOperationFactory(
            metadataItemProvider: metadataItemProvider,
            operationQueue: operationQueue
        )

        self.operationQueue = operationQueue
        self.customFeeEstimator = customFeeEstimator
        self.transactionExtensionFactory = transactionExtensionFactory
        self.logger = logger
    }
}

extension ExtrinsicServiceFactory: ExtrinsicServiceCreating {
    func createExtrinsicService(
        chain: ChainProtocol,
        extrinsicVersion: Extrinsic.Version,
        submitter: ExtrinsicSubmitting?
    ) throws -> ExtrinsicServiceProtocol {
        let connection = try chainRegistry.getConnectionOrError(for: chain.chainId)
        let runtimeProvider = try chainRegistry.getRuntimeProviderOrError(for: chain.chainId)
        let chainModel = try chainRegistry.getChainOrError(for: chain.chainId)

        Logger.shared.info("Extrinsic version: \(extrinsicVersion)")

        let host = ExtrinsicFeeEstimatorHost(
            chain: chain,
            connection: connection,
            runtimeProvider: runtimeProvider,
            operationQueue: operationQueue,
            logger: logger
        )

        let feeEstimatingFactory = ExtrinsicFeeEstimatingWrapperFactory(
            host: host,
            customFeeEstimatorFactory: customFeeEstimator
        )

        return try ExtrinsicService(
            chain: chain,
            extrinsicVersion: extrinsicVersion,
            runtimeRegistry: runtimeProvider,
            feeEstimationRegistry: ExtrinsicFeeEstimationRegistry(
                chain: chain,
                estimatingWrapperFactory: feeEstimatingFactory,
                feeInstallingWrapperFactory: ExtrinsicFeeInstallingFactory()
            ),
            metadataHashOperationFactory: metadataHashOperationFactory,
            eraOperationFactory: MortalEraOperationFactory(chain: chainModel),
            extensions: transactionExtensionFactory.createExtensions(),
            engine: connection,
            operationQueue: operationQueue,
            timeout: JSONRPCTimeout.hour,
            submitter: submitter ?? makeForkProtectedSubmitter(
                chain: chain,
                trackingTill: .inBlock,
                extrinsicVersion: extrinsicVersion
            )
        )
    }

    func createOperationFactory(
        chain: ChainProtocol,
        extrinsicVersion: Extrinsic.Version
    ) throws -> ExtrinsicOperationFactoryProtocol {
        let connection = try chainRegistry.getConnectionOrError(for: chain.chainId)
        let runtimeProvider = try chainRegistry.getRuntimeProviderOrError(for: chain.chainId)
        let chainModel = try chainRegistry.getChainOrError(for: chain.chainId)

        let host = ExtrinsicFeeEstimatorHost(
            chain: chain,
            connection: connection,
            runtimeProvider: runtimeProvider,
            operationQueue: operationQueue,
            logger: logger
        )

        let feeEstimatingFactory = ExtrinsicFeeEstimatingWrapperFactory(
            host: host,
            customFeeEstimatorFactory: customFeeEstimator
        )

        return ExtrinsicOperationFactory(
            chain: chain,
            extrinsicVersion: extrinsicVersion,
            feeEstimationRegistry: ExtrinsicFeeEstimationRegistry(
                chain: chain,
                estimatingWrapperFactory: feeEstimatingFactory,
                feeInstallingWrapperFactory: ExtrinsicFeeInstallingFactory()
            ),
            runtimeRegistry: runtimeProvider,
            customExtensions: transactionExtensionFactory.createExtensions(),
            engine: connection,
            metadataHashOperationFactory: metadataHashOperationFactory,
            eraOperationFactory: MortalEraOperationFactory(chain: chainModel),
            operationQueue: operationQueue,
            timeout: JSONRPCTimeout.singleNode
        )
    }

    func makeForkProtectedSubmitter(
        chain: ChainProtocol,
        trackingTill: ExtrinsicTrackingTill,
        extrinsicVersion: Extrinsic.Version
    ) throws -> ExtrinsicSubmitting {
        let base = try DefaultExtrinsicSubmitter(
            operationFactory: createOperationFactory(chain: chain, extrinsicVersion: extrinsicVersion),
            operationQueue: operationQueue,
            timeout: JSONRPCTimeout.hour
        )

        return ValidatingExtrinsicSubmitterFactory.makeResubmittingSubmitter(
            base: base,
            chainId: chain.chainId,
            chainRegistry: chainRegistry,
            operationQueue: operationQueue,
            maxAttempts: 10,
            trackingTill: trackingTill,
            logger: logger
        )
    }
}
