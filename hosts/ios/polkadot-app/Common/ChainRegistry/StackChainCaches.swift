import Foundation
import Operation_iOS
import ChainRegistry
import SubstrateStorageSubscription
@preconcurrency import Keystore_iOS
import TrUAPIHost
import StructuredConcurrency

protocol StackChainCachesProtocol: AnyObject {
    func dropCaches(ofChainsIn chains: [HostChain]) async throws
}

/// Drops the cached data of the stack chains `staleChainCaches` names, and stores the core's record only once the
/// drops succeed. The storage cache is keyed by a hash of chain id and storage key, so it is dropped whole.
final class StackChainCaches: StackChainCachesProtocol {
    private let settings: SettingsManagerProtocol
    private let runtimeMetadataRepository: AnyDataProviderRepository<RuntimeMetadataItem>
    private let storageRepository: AnyDataProviderRepository<ChainStorageItem>

    init(
        settings: SettingsManagerProtocol,
        runtimeMetadataRepository: AnyDataProviderRepository<RuntimeMetadataItem>,
        storageRepository: AnyDataProviderRepository<ChainStorageItem>
    ) {
        self.settings = settings
        self.runtimeMetadataRepository = runtimeMetadataRepository
        self.storageRepository = storageRepository
    }

    func dropCaches(ofChainsIn chains: [HostChain]) async throws {
        let stale = staleChainCaches(chains: chains, record: settings.string(for: .stackChainCacheKeys))
        guard let record = stale.record else {
            return
        }

        if !stale.chainIds.isEmpty {
            try await runtimeMetadataRepository.saveOperation({ [] }, { stale.chainIds }).asyncExecute()
            try await storageRepository.deleteAllOperation().asyncExecute()
        }
        settings.set(string: record, for: .stackChainCacheKeys)
    }
}
