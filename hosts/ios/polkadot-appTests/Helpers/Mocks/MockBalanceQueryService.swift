import AssetsManagement
import ChainRegistry
import Foundation
import SubstrateSdk

@testable import polkadot_app

final class MockBalanceQueryService: BalanceQueryServicing, @unchecked Sendable {
    var freeInPlank: Balance = 0
    private(set) var queries: [ChainAssetId] = []

    func queryBalance(
        for accountId: AccountId,
        chainId: ChainId,
        assetId: UInt32
    ) async throws -> AssetBalance {
        let chainAssetId = ChainAssetId(chainId: chainId, assetId: AssetId(assetId))
        queries.append(chainAssetId)
        return AssetBalance(
            chainAssetId: chainAssetId,
            accountId: accountId,
            freeInPlank: freeInPlank,
            reservedInPlank: 0,
            frozenInPlank: 0,
            edCountMode: .basedOnFree,
            transferrableMode: .regular,
            blocked: false
        )
    }
}
