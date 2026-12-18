import Foundation
import ChainRegistry
import TrUAPIHost

protocol StackChainsSourceProtocol: AnyObject {
    func chains() async throws -> [RemoteChainModel]
}

/// Remote Config's chain list with each stack chain's entry filled in from the stack, so the wallet reaches a chain on
/// the same nodes the core uses. Without stack services the list stays as Remote Config holds it.
final class StackChainsSource: StackChainsSourceProtocol {
    // The facade holds the chain registry that holds this source.
    private unowned let remoteConfig: RemoteConfigManaging
    private let stackServices: StackServicesStoreProtocol
    private let chainCaches: StackChainCachesProtocol

    init(
        remoteConfig: RemoteConfigManaging,
        stackServices: StackServicesStoreProtocol,
        chainCaches: StackChainCachesProtocol
    ) {
        self.remoteConfig = remoteConfig
        self.stackServices = stackServices
        self.chainCaches = chainCaches
    }

    func chains() async throws -> [RemoteChainModel] {
        let services = stackServices.services()
        let config = try Self.chainConfig(remoteConfig.syncedChainConfig(), takingStackChainsFrom: services)
        let chains = try JSONDecoder().decode([RemoteChainModel].self, from: config)

        // The sync keeps the chains it has when this read fails, so drop the caches only after the chains decode, and
        // fail the read when the drop fails.
        try await chainCaches.dropCaches(ofChainsIn: services?.chains ?? [])
        return chains
    }
}

enum StackChainsSourceError: Error {
    case configNotUtf8
}

private extension StackChainsSource {
    static func chainConfig(_ config: Data, takingStackChainsFrom services: StackServices?) throws -> Data {
        guard let services else {
            return config
        }
        guard let configText = String(bytes: config, encoding: .utf8) else {
            throw StackChainsSourceError.configNotUtf8
        }
        return try Data(services.chainConfig(config: configText).utf8)
    }
}
