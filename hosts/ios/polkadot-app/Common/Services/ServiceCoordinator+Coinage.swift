import Coinage
import Foundation
import SubstrateSdk
import Operation_iOS
import ChainRegistry
import FoundationExt
import SubstrateOperation

extension ServiceCoordinator {
    /// What one coordinator builds over the Core's coinage.
    struct CoinageServices {
        let transferMonitor: CoinageTransferMonitoring
        let w3sPaymentTracking: W3sPaymentTracking
        let backupSyncService: CoinageBackupSyncServicing
    }

    static func createCoinageServices(coinageService: CoinageServicing) -> CoinageServices {
        let transferMonitor = CoinageTransferMonitor(
            claimCoinsService: coinageService.claimCoinsService,
            transferStatusService: coinageService.transferStatusService,
            denominationContext: { try await coinageService.denominationContext() },
            transferStateStore: TransferStateCoreDataStore(storageFacade: UserDataStorageFacade.shared),
            storageFacade: UserDataStorageFacade.shared
        )

        let backupSyncService = CoinageBackupSyncService(
            coinageService: coinageService,
            storageFacade: UserDataStorageFacade.shared
        )

        return CoinageServices(
            transferMonitor: transferMonitor,
            w3sPaymentTracking: createW3sPaymentTracking(coinageService: coinageService),
            backupSyncService: backupSyncService
        )
    }

    private static func createW3sPaymentTracking(coinageService: CoinageServicing) -> W3sPaymentTracking {
        W3sPaymentTrackingService(
            historyStore: W3sPaymentHistoryCoreDataStore(
                storageFacade: UserDataStorageFacade.shared
            ),
            sendVerifier: coinageService.ongoingTransferService,
            blockInfoProvider: BlockInfoProvider(
                chainRegistry: ChainRegistryFacade.sharedRegistry,
                operationQueue: OperationManagerFacade.sharedDefaultQueue,
                chainId: AppConfig.Assets.mainAsset.chainId
            )
        )
    }
}
