import AssetsManagement
import ChainRegistry
import Foundation
import SubstrateSdk

@testable import polkadot_app

final class MockBalanceQueryService: BalanceQueryServicing, @unchecked Sendable {
    struct Query: Equatable {
        let chainAssetId: ChainAssetId
        let assetId: String
    }

    var freeInPlank: Balance = 0
    private(set) var queries: [Query] = []

    func queryBalance(
        for accountId: AccountId,
        chainAssetId: ChainAssetId,
        assetId: String
    ) async throws -> AssetBalance {
        queries.append(Query(chainAssetId: chainAssetId, assetId: assetId))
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
