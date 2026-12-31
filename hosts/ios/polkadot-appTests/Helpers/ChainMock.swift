import Foundation
import SubstrateSdk
import ChainRegistry
import TrUAPIHost

@testable import polkadot_app

enum ChainMock {
    static func randomChainId() -> String {
        Data.random(of: 32)!.toHex()
    }

    static func makeHostChain(role: String, cacheKey: String = "0x4d43:1:abab") -> HostChain {
        HostChain(
            stackId: "0x4d43",
            role: role,
            genesisHash: Data(repeating: 0xAB, count: 32),
            rpc: ["wss://\(role).stack.example"],
            cacheKey: cacheKey
        )
    }

    static func makeRemoteChain(
        id: String? = nil,
        name: String,
        genesisHash: String? = nil,
        options: [String]? = nil
    ) -> RemoteChainModel {
        let chainId = id ?? randomChainId()
        return RemoteChainModel(
            chainId: chainId,
            parentId: nil,
            name: name,
            assets: [makeRemoteAsset()],
            nodes: [RemoteChainNodeModel(url: "wss://\(chainId).example.com", name: "Node", features: nil)],
            nodeSelectionStrategy: nil,
            addressPrefix: 42,
            genesisHash: genesisHash,
            types: nil,
            icon: nil,
            options: options,
            externalApi: nil,
            explorers: nil,
            additional: nil
        )
    }

    static func makeChain(id: ChainModel.Id) -> ChainModel {
        ChainModel(
            chainId: id,
            parentId: nil,
            name: id,
            assets: [],
            nodes: [],
            nodeSwitchStrategy: .roundRobin,
            addressPrefix: 0,
            explicitGenesisHash: nil,
            types: nil,
            icon: nil,
            options: nil,
            externalApis: nil,
            explorers: nil,
            order: 0,
            additional: nil,
            syncMode: .full
        )
    }

    static func makeRemoteAsset(
        id: AssetModel.Id = 0,
        symbol: String = "DOT",
        precision: UInt16 = 10,
        priceId: String? = nil,
        statemineExtras: JSON? = nil
    ) -> RemoteAssetModel {
        RemoteAssetModel(
            assetId: id,
            icon: nil,
            name: nil,
            symbol: symbol,
            precision: precision,
            priceId: priceId,
            staking: nil,
            type: statemineExtras.map { _ in AssetType.statemine.rawValue },
            typeExtras: statemineExtras,
            buyProviders: nil
        )
    }

    static func makeChainModel(
        from remote: RemoteChainModel,
        order: Int64,
        syncMode: ChainSyncMode = .full
    ) -> ChainModel {
        ChainModel(
            remoteModel: remote,
            assets: Set(remote.assets.map { AssetModel(remoteModel: $0, enabled: true) }),
            syncMode: syncMode,
            order: order
        )
    }
}
