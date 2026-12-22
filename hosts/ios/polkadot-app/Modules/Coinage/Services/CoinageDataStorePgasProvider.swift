import AssetsManagement
import BigInt
import ChainRegistry
import ChainStore
import Coinage
import Foundation
import Individuality
import Operation_iOS
import StructuredConcurrency
import SubstrateSdk

/// The transferable PGAS balance of the data store account. Asset Hub's runtime names the asset PGAS is.
final class CoinageDataStorePgasProvider: PGASBalanceProviding, @unchecked Sendable {
    private let assetHubId: ChainModel.Id
    private let chainResource: ChainResourceProtocol
    private let balanceService: BalanceQueryServicing

    init(
        assetHubId: ChainModel.Id = AppConfig.Chains.assethubChain,
        chainResource: ChainResourceProtocol,
        balanceService: BalanceQueryServicing
    ) {
        self.assetHubId = assetHubId
        self.chainResource = chainResource
        self.balanceService = balanceService
    }

    func transferableBalance(of accountId: AccountId) async throws -> BigUInt {
        let runtimeProvider = try chainResource.getRuntimeCodingServiceOrError(for: assetHubId)
        let assetId: StringCodable<UInt32> = try await runtimeProvider.fetchConstant(
            path: PGASPallet.Constants.pgasAssetId()
        )

        return try await balanceService.queryBalance(
            for: accountId,
            chainAssetId: ChainAssetId(chainId: assetHubId, assetId: AssetModel.Id(assetId.wrappedValue)),
            assetParams: .statemine(assetId: String(assetId.wrappedValue), palletName: nil)
        ).transferable
    }
}

extension PGASAccountProvisioner {
    /// The data store account's PGAS provisioner over the app's shared PGAS allowance manager.
    static func forDataStoreAccount(
        allowanceManager: any AllowanceManaging<AccountId>,
        chainRegistry: ChainRegistryProtocol
    ) -> PGASAccountProvisioner {
        PGASAccountProvisioner(
            allowanceManager: allowanceManager,
            domain: .coinage,
            balanceProvider: CoinageDataStorePgasProvider(
                chainResource: chainRegistry,
                balanceService: BalanceQueryService(
                    chainResource: chainRegistry,
                    operationQueue: OperationManagerFacade.sharedDefaultQueue
                )
            ),
            issueDiagnostics: .make(flow: "pgas-allowance", reporter: IssueReportingFacade.shared)
        )
    }
}
