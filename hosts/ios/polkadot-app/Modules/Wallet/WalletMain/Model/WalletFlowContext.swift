import Foundation
import SubstrateSdk
import Coinage
import ChainRegistry
import Products

protocol WalletFlowContextProtocol {
    var coinageService: CoinageServicing { get }
    var coinageBackupSyncService: CoinageBackupSyncServicing { get }
    var fundingService: FundingServiceProtocol { get }
    var fundingActivityCenter: FundingActivityCenterProtocol { get }
    var networkStatusService: NetworkStatusProviding { get }
    var flowState: SPAFlowState { get }
}

final class WalletFlowContext: WalletFlowContextProtocol {
    let coinageService: CoinageServicing
    let coinageBackupSyncService: CoinageBackupSyncServicing
    let fundingService: FundingServiceProtocol
    let fundingActivityCenter: FundingActivityCenterProtocol
    let networkStatusService: NetworkStatusProviding
    let flowState: SPAFlowState

    init(
        coinageService: CoinageServicing,
        coinageBackupSyncService: CoinageBackupSyncServicing,
        fundingService: FundingServiceProtocol,
        fundingActivityCenter: FundingActivityCenterProtocol,
        networkStatusService: NetworkStatusProviding,
        flowState: SPAFlowState
    ) {
        self.coinageService = coinageService
        self.coinageBackupSyncService = coinageBackupSyncService
        self.fundingService = fundingService
        self.fundingActivityCenter = fundingActivityCenter
        self.networkStatusService = networkStatusService
        self.flowState = flowState
    }
}
