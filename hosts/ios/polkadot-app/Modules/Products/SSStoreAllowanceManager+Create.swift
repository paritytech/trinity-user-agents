import Foundation
import FoundationExt
import Products
import Individuality
import ExtrinsicService
import KeyDerivation
import Operation_iOS
import SubstrateSdk
import SubstrateStorageQuery
import SubstrateOperation
import ChainRegistry
import StructuredConcurrency
import BackgroundExecution

extension SSStoreAllowanceManager {
    static func create(
        chainRegistry: ChainRegistryProtocol,
        userStorageFacade: StorageFacadeProtocol = UserDataStorageFacade.shared,
        substrateStorageFacade: StorageFacadeProtocol = SubstrateDataStorageFacade.shared,
        entropyManager: RootEntropyManaging = RootEntropyManager.shared,
        walletRepo: WalletManagerRepositoryProtocol = .shared,
        tldProvider: DotNsTldProviding = DotNsTldProviderFacade.shared
    ) -> SSStoreAllowanceManager? {
        let operationQueue = OperationManagerFacade.sharedDefaultQueue

        guard
            let tld = try? tldProvider.currentTldOrError(),
            let wallet = try? walletRepo.main()
        else {
            return nil
        }

        guard let keyResolver = try? BandersnatchKeyResolver(
            liteKeyManager: BandersnatchKeyManager.litePerson(for: tld, entropyManager: entropyManager),
            fullKeyManager: BandersnatchKeyManager.fullPerson(for: tld, entropyManager: entropyManager)
        ) else { return nil }

        let storageRequestFactory = StorageRequestFactory(
            remoteFactory: StorageKeyFactory(),
            operationManager: OperationManager(operationQueue: operationQueue)
        )

        let originFactory = AsResourcesOriginFactory(
            wallet: wallet,
            keyResolver: keyResolver,
            chainRegistry: chainRegistry,
            networkSuffixProvider: tldProvider,
            signerResolver: DerivationPathSignerResolver(entropyManager: entropyManager)
        )

        let extrinsicFacade = ExtrinsicSubmissionMonitorFacade(
            chainRegistry: chainRegistry,
            substrateStorageFacade: substrateStorageFacade,
            operationQueue: operationQueue
        )

        guard
            let chatChain = chainRegistry.getChain(for: AppConfig.Chains.chatChain),
            let submitter = try? makeSubmitter(chain: chatChain, extrinsicFacade: extrinsicFacade),
            let replacementValidator = try? makeReplacementValidator(
                chain: chatChain,
                extrinsicFacade: extrinsicFacade,
                chainRegistry: chainRegistry,
                operationQueue: operationQueue,
                logger: Logger.shared
            )
        else {
            return nil
        }

        let allowanceRepository = AllowanceRepositoryFactory(storageFacade: userStorageFacade)
            .createStatementStoreRepository()
        let accounting = StatementStoreSlotAccountant(repository: allowanceRepository)

        let serialQueue = SerialOperationQueue()

        let timeProvider = ChainTimeProvider(
            chainId: chatChain.chainId,
            chainRegistry: chainRegistry,
            storageRequestFactory: storageRequestFactory
        )

        let slotInfoProvider = StatementStoreSlotInfoProvider(
            chainId: chatChain.chainId,
            chainRegistry: chainRegistry,
            storageRequestFactory: storageRequestFactory,
            networkSuffixProvider: tldProvider,
            resourcesParameters: ResourcesParametersFacade.shared,
            chainTimeProvider: timeProvider,
            originPersonProvider: ChainOriginPersonProvider(
                chainId: chatChain.chainId,
                chainRegistry: chainRegistry,
                keyResolver: keyResolver
            ),
            accounting: accounting,
            logger: Logger.shared
        )

        let capabilities = StatementStoreRuntimeCapabilities(
            chainId: chatChain.chainId,
            chainRegistry: chainRegistry
        )
        let allocator = StatementStoreSlotAllocator(
            chainId: chatChain.chainId,
            dependencies: .init(
                originFactory: originFactory,
                submitter: submitter,
                slotInfoProvider: slotInfoProvider,
                replacementValidator: replacementValidator,
                capabilities: capabilities,
                resourcesParameters: ResourcesParametersFacade.shared
            ),
            serialQueue: serialQueue
        )

        let renewer = StatementStoreSlotRenewer(
            chainId: chatChain.chainId,
            slotInfoProvider: slotInfoProvider,
            accounting: accounting,
            submitter: submitter,
            originFactory: originFactory,
            chainTimeProvider: timeProvider,
            serialQueue: serialQueue,
            issueDiagnostics: .make(reporter: IssueReportingFacade.shared),
            logger: Logger.shared
        )

        return SSStoreAllowanceManager(
            repository: allowanceRepository,
            allocator: allocator,
            slotInfoProvider: slotInfoProvider,
            renewer: renewer,
            backgroundExecutor: ConnectionRetainingExecutor(provider: chainRegistry),
            issueDiagnostics: .make(flow: "statement-store-allowance", reporter: IssueReportingFacade.shared)
        )
    }
}

private extension SSStoreAllowanceManager {
    static func makeSubmitter(
        chain: ChainModel,
        extrinsicFacade: ExtrinsicSubmissionMonitorFacade
    ) throws -> SlotAssignmentSubmitter {
        let monitorFactory = try extrinsicFacade.createMonitorFactory(chain: chain, requiring: .statementStore)
        return SlotAssignmentSubmitter(monitorFactory: monitorFactory)
    }

    static func makeReplacementValidator(
        chain: ChainModel,
        extrinsicFacade: ExtrinsicSubmissionMonitorFacade,
        chainRegistry: ChainRegistryProtocol,
        operationQueue: OperationQueue,
        logger: LoggerProtocol
    ) throws -> SlotReplacementValidator {
        let operationFactory = try extrinsicFacade.createOperationFactory(chain: chain, requiring: .statementStore)
        return SlotReplacementValidator(
            operationFactory: operationFactory,
            validationApi: TaggedTransactionQueueApi(chainRegistry: chainRegistry, operationQueue: operationQueue),
            blockInfoProvider: BlockInfoProvider(
                chainRegistry: chainRegistry,
                operationQueue: operationQueue,
                chainId: chain.chainId
            ),
            logger: logger
        )
    }
}
