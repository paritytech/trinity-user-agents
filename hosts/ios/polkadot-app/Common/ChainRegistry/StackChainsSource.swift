import Foundation
import ChainRegistry
import SubstrateSdkExt
import TrUAPIHost

protocol StackChainsSourceProtocol: AnyObject {
    /// The stack's chains, with the looks `chainList` gives them. `chainList` is Remote Config's `chains_v2`.
    func chains(chainList: String) throws -> [StackChain]
}

/// A chain of the stack, as the core gives it and as the registry takes it.
struct StackChain: Equatable {
    let hostChain: HostChain
    let model: RemoteChainModel
    /// Whether Remote Config has an entry for the chain. If not, what an entry gives, such as the name and assets, is a
    /// placeholder in `model`.
    let hasEntry: Bool
}

/// The chains of the stack the app launched on, so the wallet reaches each one on the nodes the core uses. The entry
/// Remote Config has under a chain's id says how the chain looks, such as its name and assets.
final class StackChainsSource: StackChainsSourceProtocol {
    private let launchServices: () -> StackServices?
    private let logger: LoggerProtocol

    init(
        launchServices: @escaping () -> StackServices?,
        logger: LoggerProtocol
    ) {
        self.launchServices = launchServices
        self.logger = logger
    }

    func chains(chainList: String) throws -> [StackChain] {
        guard let services = launchServices() else {
            throw StackChainsSourceError.noStackServices
        }
        let entries = try readableEntries(of: chainList)
        return services.chains.map { chain in
            let entry = entries.first { $0.chainId == chain.chainId }
            warnIfEntryIsOfAnotherChain(entry, than: chain)
            return StackChain(
                hostChain: chain,
                model: services.remoteChain(chain, lookingLike: entry),
                hasEntry: entry != nil
            )
        }
    }
}

private extension StackChainsSource {
    /// The entries of `chainList` the app can read. One it cannot read is skipped, so only its own
    /// chain goes without.
    func readableEntries(of chainList: String) throws -> [RemoteChainModel] {
        let entries = try JSONDecoder().decode([ChainEntry].self, from: Data(chainList.utf8))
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
    /// `chain` as the registry takes it. A chain without an `entry` has its role as its name and no assets.
    func remoteChain(_ chain: HostChain, lookingLike entry: RemoteChainModel?) -> RemoteChainModel {
        let relayId = chains.map(\.chainId).first { $0 == AppConfig.Chains.relayChain }
        return RemoteChainModel(
            chainId: chain.chainId,
            parentId: chain.chainId == relayId ? nil : relayId,
            name: entry?.name ?? chain.role,
            assets: entry?.assets ?? [],
            nodes: chain.rpc.map { RemoteChainNodeModel(url: $0, name: $0, features: nil) },
            // Each app starts at a random node, so the apps on a stack spread over them.
            nodeSelectionStrategy: ChainModel.NodeSwitchStrategy.uniform.rawValue,
            addressPrefix: entry?.addressPrefix ?? UInt16(SNAddressType.genericSubstrate.rawValue),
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
