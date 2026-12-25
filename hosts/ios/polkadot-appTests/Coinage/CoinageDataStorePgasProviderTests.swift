import AssetsManagement
import BigInt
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
        let provider = CoinageDataStorePgasProvider(
            chainResource: chainRegistry,
            balanceService: SingleBalanceService(chainAssetId: pgas, assetId: "2000000000", free: 7)
        )

        let balance = try await provider.transferableBalance(of: Data(repeating: 1, count: 32))

        #expect(balance == 7)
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

/// Holds one asset, and gives any other an empty balance, as the chain does.
private struct SingleBalanceService: BalanceQueryServicing {
    let chainAssetId: ChainAssetId
    let assetId: String
    let free: BigUInt

    func queryBalance(
        for accountId: AccountId,
        chainAssetId: ChainAssetId,
        assetId: String
    ) async throws -> AssetBalance {
        let isHeld = chainAssetId == self.chainAssetId && assetId == self.assetId
        return AssetBalance(
            chainAssetId: chainAssetId,
            accountId: accountId,
            freeInPlank: isHeld ? free : 0,
            reservedInPlank: 0,
            frozenInPlank: 0,
            edCountMode: .basedOnFree,
            transferrableMode: .regular,
            blocked: false
        )
    }
}
