import ChainStore
import Foundation
import SubstrateSdk

public protocol BalanceQueryServicing {
    /// The balance of the asset that has `assetId` in the Assets pallet of the chain with `chainId`. The
    /// `chainAssetId` of the result has that id too, not the one the app saves an asset under.
    func queryBalance(
        for accountId: AccountId,
        chainId: ChainId,
        assetId: UInt32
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
        chainId: ChainId,
        assetId: UInt32
    ) async throws -> AssetBalance {
        try await AssetsBalanceHandler(
            chainResource: chainResource,
            operationQueue: operationQueue
        ).queryBalance(
            for: accountId,
            chainId: chainId,
            assetId: assetId
        )
    }
}
