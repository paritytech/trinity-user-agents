import Foundation
import Products
import TrUAPIHost
import ExtrinsicService
import Individuality
import KeyDerivation
import Operation_iOS
import SubstrateStorageQuery
import SubstrateSdk
import ChainRegistry
import BackgroundExecution

extension PGASAllowanceManager {
    static func create(
        chainRegistry: ChainRegistryProtocol,
        userStorageFacade: StorageFacadeProtocol = UserDataStorageFacade.shared,
        substrateStorageFacade: StorageFacadeProtocol = SubstrateDataStorageFacade.shared,
        entropyManager: RootEntropyManaging = RootEntropyManager.shared,
        tldProvider: DotNsTldProviding = DotNsTldProviderFacade.shared,
        stack: Stack? = TrUAPIBundledStack.opened
    ) -> PGASAllowanceManager? {
        let operationQueue = OperationManagerFacade.sharedDefaultQueue

        guard let stack else {
            return nil
        }

        let keyResolver = BandersnatchKeyResolver(
            liteKeyManager: BandersnatchKeyManager.litePerson(in: stack, entropyManager: entropyManager),
            fullKeyManager: BandersnatchKeyManager.fullPerson(in: stack, entropyManager: entropyManager)
        )

        let storageRequestFactory = StorageRequestFactory(
            remoteFactory: StorageKeyFactory(),
            operationManager: OperationManager(operationQueue: operationQueue)
        )

        let pgasOriginFactory = PGasOriginFactory(
            keyResolver: keyResolver,
            chainRegistry: chainRegistry,
            storageRequestFactory: storageRequestFactory,
            networkSuffixProvider: tldProvider
        )

        let extrinsicFacade = ExtrinsicSubmissionMonitorFacade(
            chainRegistry: chainRegistry,
            substrateStorageFacade: substrateStorageFacade,
            operationQueue: operationQueue
        )

        let logger = Logger.shared

        guard let ahChain = chainRegistry.getChain(for: AppConfig.Chains.assethubChain) else {
            logger.error("PGAS disabled: AssetHub chain not found in registry")
            return nil
        }

        let monitorFactory: ExtrinsicSubmitMonitorFactoryProtocol

        do {
            monitorFactory = try extrinsicFacade.createMonitorFactory(
                chain: ahChain,
                building: .pgasClaim
            )
        } catch {
            logger.error("PGAS disabled: monitor factory failed: \(error)")
            return nil
        }

        let chainTimeProvider = ChainTimeProvider(
            chainId: ahChain.chainId,
            chainRegistry: chainRegistry,
            storageRequestFactory: storageRequestFactory
        )

        let slotInfoProvider = PGASSlotInfoProvider(
            chainId: ahChain.chainId,
            peopleChainId: AppConfig.Chains.peopleChain,
            chainRegistry: chainRegistry,
            storageRequestFactory: storageRequestFactory,
            networkSuffixProvider: tldProvider,
            keyResolver: keyResolver,
            chainTimeProvider: chainTimeProvider
        )

        let allocator = PGASSlotAllocator(
            submissionChainId: ahChain.chainId,
            originChainId: AppConfig.Chains.peopleChain,
            originFactory: pgasOriginFactory,
            submitter: SlotAssignmentSubmitter(monitorFactory: monitorFactory),
            slotInfoProvider: slotInfoProvider
        )

        return PGASAllowanceManager(
            repository: AllowanceRepositoryFactory(storageFacade: userStorageFacade).createPGASRepository(),
            allocator: allocator,
            slotInfoProvider: slotInfoProvider,
            backgroundExecutor: ConnectionRetainingExecutor(provider: chainRegistry)
        )
    }
}
