import Foundation
import StructuredConcurrency
import SubstrateSdkExt

extension RuntimeSyncService: RuntimeSyncServiceProtocol {
    public func register(chain: ChainModel, with connection: ChainConnection) {
        mutex.lock()

        defer {
            mutex.unlock()
        }

        if knownChains[chain.chainId] == nil {
            knownChains[chain.chainId] = connection
        }
    }

    public func unregisterIfExists(chainId: ChainModel.Id) {
        mutex.lock()

        defer {
            mutex.unlock()
        }

        clearOperations(for: chainId)
        knownChains[chainId] = nil
    }

    public func apply(version: RuntimeVersion, for chainId: ChainModel.Id) {
        mutex.lock()

        defer {
            mutex.unlock()
        }

        clearOperations(for: chainId)

        performSync(for: chainId, newVersion: version)
    }

    public func removeMetadata(for chainIds: [ChainModel.Id]) async throws {
        try await repository.saveOperation({ [] }, { chainIds }).asyncExecute()
    }

    public func hasChain(with chainId: ChainModel.Id) -> Bool {
        mutex.lock()

        defer {
            mutex.unlock()
        }

        return knownChains[chainId] != nil
    }

    public func isChainSyncing(_ chainId: ChainModel.Id) -> Bool {
        mutex.lock()

        defer {
            mutex.unlock()
        }

        return (syncingChains[chainId] != nil) || (retryAttempts[chainId] != nil)
    }
}
