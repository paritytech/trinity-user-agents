import Foundation
import ChainRegistry
import SubstrateSdkExt
import TrUAPIHost

protocol StackChainsSourceProtocol: AnyObject {
    func chains() async throws -> [RemoteChainModel]
}

/// The chains of the stack the app launched on, so the wallet reaches each one on the nodes the core uses. The entry
/// Remote Config has under a chain's id says how the chain looks, such as its name and assets. What the core read from
/// the chain itself, its native token, its address prefix and the payment asset, replaces what the entry says of it.
final class StackChainsSource: StackChainsSourceProtocol {
    // The facade holds the chain registry that holds this source.
    private unowned let remoteConfig: RemoteConfigManaging
    private let stackServices: StackServicesStoreProtocol
    private let chainFacts: (StackServices) throws -> [String: ChainFacts]
    private let chainCaches: StackChainCachesProtocol

    /// `chainFacts` gives what the core read from the stack's chains, by chain id.
    init(
        remoteConfig: RemoteConfigManaging,
        stackServices: StackServicesStoreProtocol,
        chainFacts: @escaping (StackServices) throws -> [String: ChainFacts],
        chainCaches: StackChainCachesProtocol
    ) {
        self.remoteConfig = remoteConfig
        self.stackServices = stackServices
        self.chainFacts = chainFacts
        self.chainCaches = chainCaches
    }

    func chains() async throws -> [RemoteChainModel] {
        guard let services = stackServices.services() else {
            throw StackChainsSourceError.noStackServices
        }
        let entries = try JSONDecoder().decode([RemoteChainModel].self, from: remoteConfig.syncedChainConfig())
        let facts = try chainFacts(services)
        let chains = services.chains.map { chain in
            services.remoteChain(
                chain,
                lookingLike: entries.first { $0.chainId == chain.chainId },
                describedBy: facts[chain.chainId]
            )
        }

        // The sync keeps the chains it has when this read fails, so drop the caches only once the chains are read, and
        // fail the read when the drop fails.
        try await chainCaches.dropCaches(ofChainsIn: services.chains)
        return chains
    }
}

enum StackChainsSourceError: Error {
    case noStackServices
}

private extension StackServices {
    /// `chain` as the registry takes it. A chain without an `entry` has its role as its name, and no assets but those
    /// in `facts`.
    func remoteChain(
        _ chain: HostChain,
        lookingLike entry: RemoteChainModel?,
        describedBy facts: ChainFacts?
    ) -> RemoteChainModel {
        let relayId = chains.map(\.chainId).first { $0 == AppConfig.Chains.relayChain }
        return RemoteChainModel(
            chainId: chain.chainId,
            parentId: chain.chainId == relayId ? nil : relayId,
            name: entry?.name ?? chain.role,
            assets: (entry?.assets ?? []).describing(facts),
            nodes: chain.rpc.map { RemoteChainNodeModel(url: $0, name: $0, features: nil) },
            // Each app starts at a random node, so the apps on a stack spread over them.
            nodeSelectionStrategy: ChainModel.NodeSwitchStrategy.uniform.rawValue,
            addressPrefix: facts?.addressPrefix ?? entry?.addressPrefix
                ?? UInt16(SNAddressType.genericSubstrate.rawValue),
            genesisHash: chain.genesisHash.toHex(),
            types: entry?.types,
            icon: entry?.icon,
            options: entry?.options,
            externalApi: externalApi(of: chain),
            explorers: entry?.explorers,
            additional: entry?.additional
        )
    }

    /// The app looks for the HOP nodes on the Bulletin chain.
    func externalApi(of chain: HostChain) -> RemoteChainExternalApiSet? {
        guard chain.chainId == AppConfig.Chains.bulletInChain, !hopNodes.isEmpty else {
            return nil
        }
        return RemoteChainExternalApiSet(transactionHistory: nil, hop: hopNodes.compactMap { URL(string: $0) })
    }
}

private extension [RemoteAssetModel] {
    /// These assets as the chain that holds them describes them. An asset in `facts` that is not among them is added.
    /// The native token is not, so a chain that lists none still shows none.
    func describing(_ facts: ChainFacts?) -> [RemoteAssetModel] {
        guard let facts else {
            return self
        }
        let held = facts.assets
        let heldIds = Set(held.map { RemoteAssetModel.Id($0.assetId) })
        let described = held.map { asset in
            asset.remoteAsset(lookingLike: first { $0.assetId == RemoteAssetModel.Id(asset.assetId) })
        }
        let others = filter { !heldIds.contains($0.assetId) }.map { asset in
            guard asset.assetId == AssetModel.utilityAssetId, let token = facts.nativeToken else {
                return asset
            }
            return asset.named(by: token)
        }
        return others + described
    }
}

private extension RemoteAssetModel {
    /// This asset with the symbol and decimals of `token`.
    func named(by token: Token) -> RemoteAssetModel {
        RemoteAssetModel(
            assetId: assetId,
            icon: icon,
            name: name,
            symbol: token.symbol,
            precision: UInt16(token.decimals),
            priceId: priceId,
            staking: staking,
            type: type,
            typeExtras: typeExtras,
            buyProviders: buyProviders
        )
    }
}

private extension HeldAsset {
    /// This asset as the registry takes it, with the name, icon and price of its `entry`.
    func remoteAsset(lookingLike entry: RemoteAssetModel?) -> RemoteAssetModel {
        RemoteAssetModel(
            assetId: RemoteAssetModel.Id(assetId),
            icon: entry?.icon,
            name: entry?.name,
            symbol: token.symbol,
            precision: UInt16(token.decimals),
            priceId: entry?.priceId,
            staking: entry?.staking,
            type: AssetType.statemine.rawValue,
            typeExtras: .dictionaryValue(["assetId": .stringValue(key), "palletName": .stringValue(pallet)]),
            buyProviders: entry?.buyProviders
        )
    }
}
