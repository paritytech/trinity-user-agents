import Foundation
import ChainRegistry
import SubstrateSdk
import SubstrateSdkExt
import TrUAPIHost

protocol StackChainsSourceProtocol: AnyObject {
    func chains() async throws -> [RemoteChainModel]
}

/// The chains of the stack the app launched on, so the wallet reaches each one on the nodes the core uses. What a chain
/// says of itself, its native token, its address prefix and the payment asset, comes from the core.
final class StackChainsSource: StackChainsSourceProtocol {
    private let launchServices: () -> StackServices?
    private let chainFacts: (StackServices) throws -> [String: ChainFacts]
    private let chainCaches: StackChainCachesProtocol

    /// `chainFacts` gives what the stack's chains say of themselves, by chain id.
    init(
        launchServices: @escaping () -> StackServices?,
        chainFacts: @escaping (StackServices) throws -> [String: ChainFacts],
        chainCaches: StackChainCachesProtocol
    ) {
        self.launchServices = launchServices
        self.chainFacts = chainFacts
        self.chainCaches = chainCaches
    }

    func chains() async throws -> [RemoteChainModel] {
        guard let services = launchServices() else {
            throw StackChainsSourceError.noStackServices
        }
        let facts = try chainFacts(services)
        let chains = services.chains.map { services.remoteChain($0, describedBy: facts[$0.chainId]) }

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
    /// `chain` as the registry takes it, with the assets `facts` names.
    func remoteChain(_ chain: HostChain, describedBy facts: ChainFacts?) -> RemoteChainModel {
        let relayId = chains.map(\.chainId).first { $0 == AppConfig.Chains.relayChain }
        return RemoteChainModel(
            chainId: chain.chainId,
            parentId: chain.chainId == relayId ? nil : relayId,
            name: chain.role,
            assets: facts?.remoteAssets ?? [],
            nodes: chain.rpc.map { RemoteChainNodeModel(url: $0, name: $0, features: nil) },
            // Each app starts at a random node, so the apps on a stack spread over them.
            nodeSelectionStrategy: ChainModel.NodeSwitchStrategy.uniform.rawValue,
            addressPrefix: facts?.addressPrefix ?? UInt16(SNAddressType.genericSubstrate.rawValue),
            genesisHash: chain.genesisHash.toHex(),
            types: nil,
            icon: nil,
            options: chain.syncOptions,
            externalApi: externalApi(of: chain),
            explorers: nil,
            additional: chain.blockTime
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

private extension HostChain {
    /// The app's own features read these chains, so it keeps their runtime metadata. To any other chain of the stack it
    /// keeps only a connection.
    var syncOptions: [String]? {
        let ownChains = [
            AppConfig.Chains.peopleChain,
            AppConfig.Chains.assethubChain,
            AppConfig.Chains.bulletInChain
        ]
        return ownChains.contains(chainId) ? [RemoteOnlyChainOptions.fullSyncByDefault.rawValue] : nil
    }

    /// How long a transaction stays valid is counted in blocks, and the chains' runtimes do not say how long theirs
    /// take.
    var blockTime: JSON? {
        guard let target = ChainConnectionTarget.allCases.first(where: { $0.chainId == chainId }) else {
            return nil
        }
        let milliseconds = UInt64(target.fallbackBlockTime / .milliseconds(1))
        return .dictionaryValue(["defaultBlockTime": .unsignedIntValue(milliseconds)])
    }
}

private extension ChainFacts {
    /// The chain's native token and the payment asset, when the chain has them.
    var remoteAssets: [RemoteAssetModel] {
        let native = nativeToken.map {
            RemoteAssetModel(assetId: AssetModel.utilityAssetId, token: $0, priceId: nil, type: nil, typeExtras: nil)
        }
        let payment = paymentAsset.map { asset in
            RemoteAssetModel(
                assetId: RemoteAssetModel.Id(asset.assetId),
                token: asset.token,
                priceId: Self.paymentAssetPriceId,
                type: AssetType.statemine.rawValue,
                typeExtras: .dictionaryValue([
                    "assetId": .stringValue(asset.key),
                    "palletName": .stringValue(asset.pallet)
                ])
            )
        }
        return [native, payment].compactMap { $0 }
    }

    /// The payment asset is a US dollar token without a price of its own on CoinGecko, so the app shows Tether's.
    static let paymentAssetPriceId = "tether"
}

private extension RemoteAssetModel {
    init(assetId: Id, token: Token, priceId: String?, type: String?, typeExtras: JSON?) {
        self.init(
            assetId: assetId,
            icon: nil,
            name: nil,
            symbol: token.symbol,
            precision: UInt16(token.decimals),
            priceId: priceId,
            staking: nil,
            type: type,
            typeExtras: typeExtras,
            buyProviders: nil
        )
    }
}
