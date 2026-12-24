import ChainStore
import Foundation
import SubstrateSdk

public protocol BalanceQueryServicing {
    func queryBalance(
        for accountId: AccountId,
        chainAssetId: ChainAssetId,
        assetId: String,
        palletName: String?
    ) async throws -> AssetBalance
}

public final class BalanceQueryService {
    private let chainResource: ChainResourceProtocol
    private let operationQueue: OperationQueue

    public init(
        chainResource: ChainResourceProtocol,
        operationQueue: OperationQueue
    ) {
        self.chainResource = chainResource
        self.operationQueue = operationQueue
    }
}

extension BalanceQueryService: BalanceQueryServicing {
    public func queryBalance(
        for accountId: AccountId,
        chainAssetId: ChainAssetId,
        assetId: String,
        palletName: String?
    ) async throws -> AssetBalance {
        try await AssetsBalanceHandler(
            chainResource: chainResource,
            operationQueue: operationQueue
        ).queryBalance(
            for: accountId,
            chainAssetId: chainAssetId,
            assetId: assetId,
            palletName: palletName
        )
    }
}
