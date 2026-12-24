import Foundation
import ChainRegistry
import SubstrateSdkExt
import TrUAPIHost

protocol StackChainsSourceProtocol: AnyObject {
    /// The stack's chains. One without an entry in Remote Config looks as it does in `installed`.
    func chains(installed: [ChainModel]) throws -> [StackChain]
}

/// A chain of the stack, as the core gives it and as the registry takes it.
struct StackChain: Equatable {
    let hostChain: HostChain
    let model: RemoteChainModel
    /// Whether Remote Config has an entry for the chain. If not, `model` has the installed chain's name, assets and
    /// other looks, or placeholders when the chain is not installed.
    let hasEntry: Bool
}

/// The chains of the stack the app launched on, so the wallet reaches each one on the nodes the core uses. The entry
/// Remote Config has under a chain's id says how the chain looks, such as its name and assets. What the core says of the
/// chain, its native token, its address prefix and the payment asset, replaces what the entry says of it.
final class StackChainsSource: StackChainsSourceProtocol {
    // The facade holds the chain registry that holds this source.
    private unowned let remoteConfig: RemoteConfigManaging
    private let launchServices: () -> StackServices?
    private let chainFacts: (StackServices) throws -> [String: ChainFacts]
    private let logger: LoggerProtocol

    /// `chainFacts` gives what the stack's chains say of themselves, by chain id.
    init(
        remoteConfig: RemoteConfigManaging,
        launchServices: @escaping () -> StackServices?,
        chainFacts: @escaping (StackServices) throws -> [String: ChainFacts],
        logger: LoggerProtocol
    ) {
        self.remoteConfig = remoteConfig
        self.launchServices = launchServices
        self.chainFacts = chainFacts
        self.logger = logger
    }

    func chains(installed: [ChainModel]) throws -> [StackChain] {
        guard let services = launchServices() else {
            throw StackChainsSourceError.noStackServices
        }
        let entries = try readableEntries()
        let facts = try chainFacts(services)
        return services.chains.map { chain in
            let entry = entries.first { $0.chainId == chain.chainId }
            warnIfEntryIsOfAnotherChain(entry, than: chain)
            let installedChain = installed.first { $0.chainId == chain.chainId }
            return StackChain(
                hostChain: chain,
                model: services.remoteChain(
                    chain,
                    lookingLike: entry ?? installedChain.map(RemoteChainModel.init(entryFieldsOf:)),
                    describedBy: facts[chain.chainId]
                ),
                hasEntry: entry != nil
            )
        }
    }
}

private extension StackChainsSource {
    /// The entries of Remote Config's chain list the app can read. One it cannot read is skipped, so only its own
    /// chain goes without.
    func readableEntries() throws -> [RemoteChainModel] {
        let entries = try JSONDecoder().decode([ChainEntry].self, from: remoteConfig.syncedChainConfig())
        return entries.compactMap { entry in
            switch entry.chain {
            case let .success(chain):
                return chain
            case let .failure(error):
                logger.warning("[ChainSync] Skipping an entry of Remote Config's chain list: \(error)")
                return nil
            }
        }
    }

    /// Only a warning, because after a testnet wipe the entry still has the old genesis hash and its looks are right.
    func warnIfEntryIsOfAnotherChain(_ entry: RemoteChainModel?, than chain: HostChain) {
        let stackGenesis = chain.genesisHash.toHex()
        guard let entryGenesis = entry?.genesisHash, entryGenesis != stackGenesis else {
            return
        }
        logger.warning(
            "[ChainSync] Remote Config's \(chain.chainId) has genesis \(entryGenesis), the stack's has \(stackGenesis)"
        )
    }
}

enum StackChainsSourceError: Error {
    case noStackServices
}

/// An entry of Remote Config's chain list, or why the app cannot read it.
private struct ChainEntry: Decodable {
    let chain: Result<RemoteChainModel, Error>

    init(from decoder: Decoder) {
        chain = Result { try RemoteChainModel(from: decoder) }
    }
}

private extension StackServices {
    /// `chain` as the registry takes it. A chain without an `entry` has its role as its name, and no assets but the one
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

private extension RemoteChainModel {
    /// The fields of `chain` that an entry gives.
    init(entryFieldsOf chain: ChainModel) {
        self.init(
            chainId: chain.chainId,
            parentId: nil,
            name: chain.name,
            assets: chain.assets.filter { $0.source == .remote }.map(RemoteAssetModel.init(asset:)),
            nodes: [],
            nodeSelectionStrategy: nil,
            addressPrefix: chain.addressPrefix,
            genesisHash: nil,
            types: chain.types,
            icon: chain.icon,
            options: chain.options?.map(\.rawValue),
            externalApi: nil,
            explorers: chain.explorers,
            additional: chain.additional
        )
    }
}

private extension RemoteAssetModel {
    init(asset: AssetModel) {
        self.init(
            assetId: asset.assetId,
            icon: asset.icon,
            name: asset.name,
            symbol: asset.symbol,
            precision: asset.precision,
            priceId: asset.priceId,
            staking: asset.stakings?.map(\.rawValue),
            type: asset.type,
            typeExtras: asset.typeExtras,
            buyProviders: asset.buyProviders
        )
    }
}

private extension [RemoteAssetModel] {
    /// These assets as the core describes them in `facts`. The payment asset is added when it is not among them.
    /// The native token is not, so a chain that lists none still shows none.
    func describing(_ facts: ChainFacts?) -> [RemoteAssetModel] {
        let named = map { asset in
            guard asset.assetId == AssetModel.utilityAssetId, let token = facts?.nativeToken else {
                return asset
            }
            return asset.named(by: token)
        }
        guard let paymentAsset = facts?.paymentAsset else {
            return named
        }
        let paymentAssetId = RemoteAssetModel.Id(paymentAsset.assetId)
        let entry = first { $0.assetId == paymentAssetId }
        return named.filter { $0.assetId != paymentAssetId } + [paymentAsset.remoteAsset(lookingLike: entry)]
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
