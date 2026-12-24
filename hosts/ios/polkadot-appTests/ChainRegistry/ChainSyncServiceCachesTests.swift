import Foundation
import Keystore_iOS
import Operation_iOS
import StructuredConcurrency
import Testing
import ChainRegistry
import SubstrateStorageSubscription
import TrUAPIHost

@testable import polkadot_app

@Suite(.timeLimit(.minutes(1)))
struct ChainSyncServiceCachesTests {
    /// The app may hold metadata and storage under a stack chain's id from before it read chains from the stack, and
    /// they may belong to a different chain than the stack's. With no key to compare, the app drops them once.
    @Test
    func aChainWithNoKeyYetLosesWhatTheAppCachedUnderItsId() async throws {
        let caches = Fixture()
        try await caches.seed(metadataFor: ["release-people", "hydration"])

        try await caches.sync([Self.people(cacheKey: "a")])

        #expect(try await caches.cached() == Cached(metadataFor: ["hydration"], storageItems: 0))
    }

    /// A chain whose key stays keeps its metadata, so a relaunch does not refetch it. A chain whose key moved, from a
    /// restart, a new generation or another stack, loses its metadata and the storage cache, which the app cannot
    /// select per chain.
    @Test
    func onlyAMovedKeyDropsTheCaches() async throws {
        let caches = Fixture()
        let assetHub = Self.chain(role: "AssetHub", chainId: "release-ah", cacheKey: "a")
        try await caches.sync([Self.people(cacheKey: "a"), assetHub])
        try await caches.seed(metadataFor: ["release-people", "release-ah"])

        try await caches.sync([Self.people(cacheKey: "a"), assetHub])
        let afterRelaunch = try await caches.cached()
        try await caches.sync([Self.people(cacheKey: "b"), assetHub])
        let afterMove = try await caches.cached()

        #expect(afterRelaunch == Cached(metadataFor: ["release-ah", "release-people"], storageItems: 1))
        #expect(afterMove == Cached(metadataFor: ["release-ah"], storageItems: 0))
    }

    /// Saving a moved chain over caches that are still there would let the wallet read the old chain's data under its
    /// id. So a failed delete keeps the chains as they are and stores no key, and the next sync drops again.
    @Test
    func aFailedDeleteKeepsTheChainsAndStoresNoKey() async throws {
        let caches = Fixture()
        caches.failingStorage.fails = true
        try await caches.seed(metadataFor: ["release-people"])

        try await caches.sync([Self.people(cacheKey: "a")])
        let savedAfterFailure = try await caches.savedChainIds()
        caches.failingStorage.fails = false
        try await caches.seed(metadataFor: ["release-people"])
        try await caches.sync([Self.people(cacheKey: "a")])

        #expect(savedAfterFailure == [])
        #expect(try await caches.savedChainIds() == ["release-people"])
        #expect(try await caches.cached() == Cached(metadataFor: [], storageItems: 0))
    }

    /// When the chains cannot be read the sync keeps the ones it has, which still match their caches.
    @Test
    func aFailedReadDropsNoCache() async throws {
        let caches = Fixture()
        try await caches.seed(metadataFor: ["release-people"])
        caches.source.errorToThrow = StackChainsSourceError.noStackServices

        try await caches.sync([Self.people(cacheKey: "a")])

        #expect(try await caches.cached() == Cached(metadataFor: ["release-people"], storageItems: 1))
    }
}

private struct Cached: Equatable {
    let metadataFor: Set<String>
    let storageItems: Int
}

private struct Fixture {
    let runtimeMetadata = InMemoryDataProviderRepository<RuntimeMetadataItem>()
    let failingStorage = FailingDeletesRepository()
    let source = MockStackChainsSource()
    private let chains = InMemoryDataProviderRepository<ChainModel>()
    private let settings = InMemorySettingsManager()

    /// Runs one sync of `stackChains` to its end, as a launch does.
    func sync(_ stackChains: [HostChain]) async throws {
        source.chainsToReturn = stackChains.map { chain in
            StackChain(
                hostChain: chain,
                model: ChainMock.makeRemoteChain(id: chain.chainId, name: chain.role),
                hasLooks: true
            )
        }
        let eventCenter = MockEventCenter()
        let service = ChainSyncService(
            chainsSource: source,
            chainConverter: ChainModelConverter(),
            repository: AnyDataProviderRepository(chains),
            runtimeMetadataRepository: AnyDataProviderRepository(runtimeMetadata),
            storageRepository: AnyDataProviderRepository(failingStorage),
            settings: settings,
            eventCenter: eventCenter,
            operationQueue: OperationManagerFacade.sharedDefaultQueue,
            logger: MockLogger()
        )
        service.syncUpChains()
        let event = await eventCenter.waitForEvent { $0 is ChainSyncDidComplete || $0 is ChainSyncDidFail }
        try #require(event is ChainSyncDidComplete)
    }

    func savedChainIds() async throws -> [String] {
        try await chains.fetchAllOperation(with: .init()).asyncExecute().map(\.chainId)
    }

    func seed(metadataFor chainIds: [String]) async throws {
        let items = chainIds.map { chainId in
            RuntimeMetadataItem(
                chain: chainId,
                version: 1,
                txVersion: 1,
                localMigratorVersion: 1,
                opaque: false,
                metadata: Data()
            )
        }
        try await runtimeMetadata.saveOperation({ items }, { [] }).asyncExecute()
        let storageItem = ChainStorageItem(identifier: "0x01", data: Data([1]))
        try await failingStorage.saveOperation({ [storageItem] }, { [] }).asyncExecute()
    }

    func cached() async throws -> Cached {
        let metadata = try await runtimeMetadata.fetchAllOperation(with: .init()).asyncExecute()
        let storageItems = try await failingStorage.fetchAllOperation(with: .init()).asyncExecute()
        return Cached(metadataFor: Set(metadata.map(\.chain)), storageItems: storageItems.count)
    }
}

/// Storage held in memory whose delete-all fails while `fails` is set.
private final class FailingDeletesRepository: DataProviderRepositoryProtocol, @unchecked Sendable {
    typealias Model = ChainStorageItem

    var fails = false
    private let items = InMemoryDataProviderRepository<ChainStorageItem>()

    func fetchOperation(
        by modelIdClosure: @escaping () throws -> String,
        options: RepositoryFetchOptions
    ) -> BaseOperation<ChainStorageItem?> {
        items.fetchOperation(by: modelIdClosure, options: options)
    }

    func fetchAllOperation(with options: RepositoryFetchOptions) -> BaseOperation<[ChainStorageItem]> {
        items.fetchAllOperation(with: options)
    }

    func fetchOperation(
        by request: RepositorySliceRequest,
        options: RepositoryFetchOptions
    ) -> BaseOperation<[ChainStorageItem]> {
        items.fetchOperation(by: request, options: options)
    }

    func saveOperation(
        _ updateModelsBlock: @escaping () throws -> [ChainStorageItem],
        _ deleteIdsBlock: @escaping () throws -> [String]
    ) -> BaseOperation<Void> {
        items.saveOperation(updateModelsBlock, deleteIdsBlock)
    }

    func replaceOperation(_ newModelsBlock: @escaping () throws -> [ChainStorageItem]) -> BaseOperation<Void> {
        items.replaceOperation(newModelsBlock)
    }

    func fetchCountOperation() -> BaseOperation<Int> {
        items.fetchCountOperation()
    }

    func deleteAllOperation() -> BaseOperation<Void> {
        fails ? .createWithError(BaseOperationError.unexpectedDependentResult) : items.deleteAllOperation()
    }
}

private extension ChainSyncServiceCachesTests {
    static func people(cacheKey: String) -> HostChain {
        chain(role: "People", chainId: "release-people", cacheKey: cacheKey)
    }

    static func chain(role: String, chainId: String, cacheKey: String) -> HostChain {
        HostChain(role: role, chainId: chainId, genesisHash: Data(count: 32), rpc: [], cacheKey: cacheKey)
    }
}
