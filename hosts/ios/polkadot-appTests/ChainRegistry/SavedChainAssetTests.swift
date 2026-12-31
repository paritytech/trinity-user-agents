import ChainRegistry
import Operation_iOS
import StructuredConcurrency
import SubstrateSdk
import Testing

@testable import polkadot_app

struct SavedChainAssetTests {
    /// A payment notification formats its amount with the decimals of the asset it finds here. With an asset the app
    /// has not saved, the lookup has to fail, because an amount formatted with guessed decimals can be thousands of
    /// times too high.
    @Test
    func onlyASavedAssetIsFound() async throws {
        let mapper = ChainModelMapper()
        let repository = SubstrateStorageTestFacade().createRepository(mapper: AnyCoreDataMapper(mapper))
        let people = ChainMock.makeChainModel(from: ChainMock.makeRemoteChain(id: "People", name: "People"), order: 0)
        try await repository.saveOperation({ [people] }, { [] }).asyncExecute()

        let saved = try await repository.chainAsset(for: ChainAssetId(chainId: "People", assetId: 0))

        #expect(saved.asset == people.asset(for: 0))
        await #expect(throws: ChainModelError.self) {
            try await repository.chainAsset(for: ChainAssetId(chainId: "People", assetId: 1))
        }
        await #expect(throws: ChainRegistryError.self) {
            try await repository.chainAsset(for: ChainAssetId(chainId: "AssetHub", assetId: 0))
        }
    }
}
