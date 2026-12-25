import Foundation
import Operation_iOS
import StructuredConcurrency
import SubstrateSdk

public extension DataProviderRepositoryProtocol where Model == ChainModel {
    /// The saved asset `id` names. Throws when its chain is not saved, or is saved without it.
    func chainAsset(for id: ChainAssetId) async throws -> ChainAsset {
        let chain = try await fetchOperation(by: { id.chainId }, options: RepositoryFetchOptions()).asyncExecute()
        guard let chain else {
            throw ChainRegistryError.noChain(id.chainId)
        }

        return try chain.chainAssetOrError(for: id.assetId)
    }
}
