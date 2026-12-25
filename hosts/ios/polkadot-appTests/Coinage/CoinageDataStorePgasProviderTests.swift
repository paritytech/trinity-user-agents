import ChainRegistry
import Foundation
import SubstrateSdk
import Testing

@testable import polkadot_app

struct CoinageDataStorePgasProviderTests {
    /// Asset Hub's runtime says which asset PGAS is. Read as another asset, the balance looks empty, so the app claims
    /// PGAS it already has and then reports that the account is still short of it.
    @Test
    func theBalanceIsOfTheAssetTheRuntimeNames() async throws {
        let runtimeProvider = MockRuntimeProvider()
        runtimeProvider.coderFactory = try Self.assetHubCoderFactory()
        let chainRegistry = MockChainRegistry()
        chainRegistry.runtimeProviders = ["AssetHub": runtimeProvider]
        let pgas = ChainAssetId(chainId: "AssetHub", assetId: 2_000_000_000)
        let balanceService = MockBalanceQueryService()
        balanceService.freeInPlank = 7
        let provider = CoinageDataStorePgasProvider(chainResource: chainRegistry, balanceService: balanceService)

        let balance = try await provider.transferableBalance(of: Data.randomOrError(of: 32))

        #expect(balance == 7)
        #expect(balanceService.queries == [.init(chainAssetId: pgas, assetId: "2000000000")])
    }
}

private extension CoinageDataStorePgasProviderTests {
    /// The runtime of Paseo Next v2's Asset Hub, from the metadata the core's own tests read.
    static func assetHubCoderFactory() throws -> RuntimeCoderFactoryProtocol {
        let fixture = URL(
            fileURLWithPath: "../../../../rust/crates/truapi/tests/fixtures/paseo-next-asset-hub-metadata.scale",
            relativeTo: URL(fileURLWithPath: #filePath)
        )
        let item = try RuntimeMetadataItem(
            chain: "AssetHub",
            version: 1,
            txVersion: 1,
            localMigratorVersion: 1,
            opaque: false,
            metadata: Data(contentsOf: fixture)
        )
        let types = try RuntimeTypeRegistryFactory(
            signedExtensionCodersFactory: CompoundTxExtensionFactory(),
            logger: MockLogger()
        )
        .createForMetadataAndDefaultTyping(
            chain: RuntimeProviderChain(
                chainId: "AssetHub",
                typesUsage: .none,
                name: "AssetHub",
                isEthereumBased: false
            ),
            runtimeMetadataItem: item
        )
        return RuntimeCoderFactory(
            catalog: types.typeRegistryCatalog,
            specVersion: item.version,
            txVersion: item.txVersion,
            metadata: types.runtimeMetadata
        )
    }
}
