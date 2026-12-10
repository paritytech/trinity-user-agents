import Foundation
import Operation_iOS
import ChainRegistry
import SubstrateStorageSubscription
@preconcurrency import Keystore_iOS
import TrUAPIHost

protocol StackChainCachesDropping: AnyObject {
    func dropCaches(ofChainsIn chains: [HostChain]) -> CompoundOperationWrapper<Void>
}

/// Drops what the app cached from a stack chain once its `cacheKey` moves: the chain restarted from genesis, the stack
/// started a new generation, or the build runs another stack. A chain the app has no key for counts as moved, because
/// the id may have named another chain before, and a sync without stack chains forgets every key. The storage cache
/// is keyed by a hash of chain id and storage key, so it is dropped whole.
final class StackChainCaches: StackChainCachesDropping {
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

    func dropCaches(ofChainsIn chains: [HostChain]) -> CompoundOperationWrapper<Void> {
        let cachedUnder = storedCacheKeys()
        let cacheKeys = chains.reduce(into: [String: String]()) { $0[$1.chainId] = $1.cacheKey }
        guard cacheKeys != cachedUnder else {
            return .createWithResult(())
        }

        let moved = chains.filter { cachedUnder[$0.chainId] != $0.cacheKey }.map(\.chainId)
        let dropOperations = moved.isEmpty ? [] : [
            runtimeMetadataRepository.saveOperation({ [] }, { moved }),
            storageRepository.deleteAllOperation()
        ]
        let recordOperation = ClosureOperation<Void> { [settings] in
            try dropOperations.forEach { try $0.extractNoCancellableResultData() }
            settings.set(anyValue: cacheKeys, for: Self.settingsKey)
        }
        dropOperations.forEach(recordOperation.addDependency)

        return CompoundOperationWrapper(targetOperation: recordOperation, dependencies: dropOperations)
    }
}

private extension StackChainCaches {
    static var settingsKey: String { SettingsKey.stackChainCacheKeys.rawValue }

    func storedCacheKeys() -> [String: String] {
        settings.anyValue(for: Self.settingsKey) as? [String: String] ?? [:]
    }
}
