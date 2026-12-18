import Foundation
import Operation_iOS
import ChainRegistry
import SubstrateStorageSubscription
@preconcurrency import Keystore_iOS
import TrUAPIHost

protocol StackChainCachesProtocol: AnyObject {
    func dropCaches(ofChainsIn chains: [HostChain]) -> CompoundOperationWrapper<Void>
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

    func dropCaches(ofChainsIn chains: [HostChain]) -> CompoundOperationWrapper<Void> {
        let stale = staleChainCaches(chains: chains, record: settings.string(for: .stackChainCacheKeys))
        guard let record = stale.record else {
            return .createWithResult(())
        }

        let dropOperations = stale.chainIds.isEmpty ? [] : [
            runtimeMetadataRepository.saveOperation({ [] }, { stale.chainIds }),
            storageRepository.deleteAllOperation()
        ]
        let recordOperation = ClosureOperation<Void> { [settings] in
            try dropOperations.forEach { try $0.extractNoCancellableResultData() }
            settings.set(string: record, for: .stackChainCacheKeys)
        }
        dropOperations.forEach(recordOperation.addDependency)

        return CompoundOperationWrapper(targetOperation: recordOperation, dependencies: dropOperations)
    }
}
