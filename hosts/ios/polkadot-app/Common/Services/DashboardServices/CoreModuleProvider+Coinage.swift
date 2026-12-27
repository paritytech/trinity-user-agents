import Coinage
import Foundation
import SubstrateSdk
import Revive
import Operation_iOS
import KeyDerivation
import Keystore_iOS
import FoundationExt
import SubstrateOperation
import ChainRegistry
import BackgroundExecution
import DurableTransactions
import ExtrinsicService
import Individuality

extension CoreModuleProvider {
    static func createCoinage(allowanceManagerFacade: AllowanceManagerFacade) -> CoreCoinage? {
        let databaseFactory = CoinageDatabaseDependencyFactory(storageFacade: UserDataStorageFacade.shared)

        let externalPaymentStore = ExternalPaymentCoreDataStore(
            storageFacade: UserDataStorageFacade.shared
        )

        let incomingPaymentStore = IncomingPaymentCoreDataStore(
            storageFacade: UserDataStorageFacade.shared
        )

        let chainViewFactory = PinnedChainViewFactory(
            chainResource: ChainRegistryFacade.sharedRegistry,
            operationQueue: OperationManagerFacade.sharedDefaultQueue,
            logger: Logger.shared
        )
        let durableEngine = ServiceCoordinator.createDurableTransactionEngine(chainViewFactory: chainViewFactory)

        // The data store account is topped up through the same PGAS manager as everything else.
        guard let coinageService = createCoinageService(
            allowanceManager: allowanceManagerFacade.smartContractManager,
            databaseFactory: databaseFactory,
            externalPaymentStore: externalPaymentStore,
            incomingPaymentStore: incomingPaymentStore,
            durable: durableEngine,
            chainViewFactory: chainViewFactory
        ) else {
            return nil
        }

        return CoreCoinage(
            paymentsSupport: PaymentsSupport(coinageService: coinageService),
            durableTransactionEngine: durableEngine,
            allowanceManagerFacade: allowanceManagerFacade
        )
    }
}

// MARK: - CoinageService Creation

private extension CoreModuleProvider {
    static func createCoinageService(
        allowanceManager: any AllowanceManaging<AccountId>,
        databaseFactory: DatabaseDependencyFactoring,
        externalPaymentStore: ExternalPaymentStoring,
        incomingPaymentStore: IncomingPaymentStoring,
        durable: DurableTxServices,
        chainViewFactory: any PinnedChainViewFactoryProtocol
    ) -> CoinageService? {
        let logger = Logger.shared
        let chainRegistry = ChainRegistryFacade.sharedRegistry
        let coinageChainId = AppConfig.Assets.mainAsset.chainId
        let operationQueue = OperationManagerFacade.sharedDefaultQueue

        guard let chain = chainRegistry.getChain(for: coinageChainId) else {
            logger.error("Failed to get chain for coinageChainId: \(coinageChainId)")
            return nil
        }

        let vrfRepo: BandersnatchManagerRepositoryProtocol = .shared

        guard
            let connection = chainRegistry.getConnection(for: coinageChainId),
            let runtimeProvider = chainRegistry.getRuntimeProvider(for: coinageChainId),
            let fullPersonKeyManager = try? vrfRepo.fullPerson(),
            let lightPersonKeyManager = try? vrfRepo.litePerson()
        else {
            logger.error("Failed to get connection/runtime/personhood keys for coinage")
            return nil
        }

        let voucherKeypairFactory = VoucherKeypairFactory(
            entropyManager: RootEntropyManager.shared
        )

        let consumedTokenChecker = ConsumedTokenChecker(
            operationQueue: operationQueue,
            connection: connection,
            runtimeCodingService: runtimeProvider
        )
        let viewFunctionFetcher = ViewFunctionFetcher(
            executor: ViewFunctionExecutor(
                chainRegistry: chainRegistry,
                operationQueue: operationQueue
            ),
            chainId: coinageChainId
        )
        let unloadTokenResolver = UnloadTokenResolver(
            runtimeCodingService: runtimeProvider,
            viewFunctionFetcher: viewFunctionFetcher,
            consumedTokenChecker: consumedTokenChecker
        )

        let coinageOriginFactory = CoinageOriginFactory(
            chainRegistry: chainRegistry,
            operationQueue: operationQueue,
            chain: chain,
            voucherKeyFactory: voucherKeypairFactory,
            fullPersonKeyManager: fullPersonKeyManager,
            lightPersonKeyManager: lightPersonKeyManager,
            unloadTokenResolver: unloadTokenResolver,
            connection: connection,
            runtimeCodingService: runtimeProvider,
            logger: logger
        )

        let extrinsicMonitorFacade = ExtrinsicSubmissionMonitorFacade(
            chainRegistry: chainRegistry,
            substrateStorageFacade: SubstrateDataStorageFacade.shared,
            operationQueue: operationQueue
        )
        guard let monitorFactory = try? extrinsicMonitorFacade.createMonitorFactory(
            chain: chain
        ) else {
            logger.error("Failed to create extrinsic monitor factory")
            return nil
        }

        // Coinage registers its oracle with the shared engine inside `CoinageService.make`; the
        // coordinator owns the engine's lifecycle.
        let assetLedger = CoinageAssetLedgerCoreData(storageFacade: UserDataStorageFacade.shared)

        let incomingPaymentSecretStore = IncomingPaymentKeychainSecretStore(keychain: Keychain(), logger: logger)
        let incomingPaymentAcknowledger = TopUpAcknowledgementPresenter()

        guard let installation = createInstallationDependency(
            allowanceManager: allowanceManager,
            chainRegistry: chainRegistry,
            extrinsicMonitorFacade: extrinsicMonitorFacade,
            logger: logger
        ) else {
            return nil
        }

        return CoinageService.make(
            chainResource: chainRegistry,
            chain: chain,
            instanceId: AppConfig.Coinage.instanceId,
            databaseFactory: databaseFactory,
            originFactory: coinageOriginFactory,
            extrinsicMonitorFactory: monitorFactory,
            durable: durable,
            chainViewFactory: chainViewFactory,
            assetLedger: assetLedger,
            rootEntropyManager: RootEntropyManager.shared,
            applicationStateStreamFactory: ApplicationStateStreamFactory(),
            externalPaymentStore: externalPaymentStore,
            incomingPaymentStore: incomingPaymentStore,
            incomingPaymentSecretStore: incomingPaymentSecretStore,
            incomingPaymentAcknowledger: incomingPaymentAcknowledger,
            backgroundExecutor: ConnectionRetainingExecutor(provider: chainRegistry),
            recyclingStrategySettings: CoinageRecyclingStrategyStore.shared,
            privacyConfigProvider: CoinagePrivacyConfigStore.shared,
            personOriginProvider: coinageOriginFactory.personOriginProvider,
            viewFunctionFetcher: viewFunctionFetcher,
            installation: installation,
            logger: logger
        )
    }

    /// Registration and recovery of installations run against the `AccountDataStore` contract on
    /// Asset Hub, paid in PGAS by the seed's `//datastore` account.
    static func createInstallationDependency(
        allowanceManager: any AllowanceManaging<AccountId>,
        chainRegistry: ChainRegistryProtocol,
        extrinsicMonitorFacade: ExtrinsicSubmissionMonitorFacade,
        logger: LoggerProtocol
    ) -> CoinageInstallationDependency? {
        let assetHubChainId = AppConfig.Chains.assethubChain

        guard
            let assetHub = chainRegistry.getChain(for: assetHubChainId),
            let runtimeProvider = chainRegistry.getRuntimeProvider(for: assetHubChainId)
        else {
            logger.error("Installation registration: Asset Hub \(assetHubChainId) is not in the chain registry")
            return nil
        }
        let pgasProvisioner = PGASAccountProvisioner.forDataStoreAccount(
            allowanceManager: allowanceManager,
            chainRegistry: chainRegistry
        )

        let currentInstallationStore = CoinageCurrentInstallationStore(
            repository: CoinageCurrentInstallationCoreDataRepository(storageFacade: UserDataStorageFacade.shared),
            keystore: Keychain(),
            tags: CoinageInstallationKeychainTags()
        )

        return CoinageInstallationDependency(
            currentInstallationStore: currentInstallationStore,
            chainId: assetHubChainId,
            runtimeService: runtimeProvider,
            reviveApi: ReviveContractApi(
                chainId: assetHubChainId,
                chainResource: chainRegistry,
                operationQueue: OperationManagerFacade.sharedDefaultQueue
            ),
            configProvider: AccountDataStoreConfigProvider(),
            pgasProvisioner: pgasProvisioner,
            feeEstimator: CoinageRegistrationFeeEstimator(
                chain: assetHub,
                extrinsicFacade: extrinsicMonitorFacade,
                versionProvider: ExtrinsicVersionProvider()
            )
        )
    }
}
