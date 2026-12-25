import Foundation
import Keystore_iOS
import Operation_iOS
import StructuredConcurrency
import Testing
import ChainRegistry
import EventCenter
import TrUAPIHost

@testable import polkadot_app

@Suite(.timeLimit(.minutes(1)))
struct ChainSyncServiceCachesTests {
    /// The app may hold metadata under a stack chain's id from before it read chains from the stack, and it may belong
    /// to a different chain than the stack's. With no key to compare, the app drops it once.
    @Test
    func aChainWithNoKeyYetLosesWhatTheAppCachedUnderItsId() async throws {
        let caches = Fixture()
        try await caches.seed(metadataFor: ["People", "hydration"])

        await caches.sync([Self.people(cacheKey: "a")])

        #expect(try await caches.cachedMetadata() == ["hydration"])
    }

    /// A chain whose key stays keeps its metadata, so a relaunch does not refetch it. A chain whose key moved, from a
    /// restart, a new generation or another stack, loses its metadata.
    @Test
    func onlyAMovedKeyDropsTheMetadata() async throws {
        let caches = Fixture()
        let assetHub = Self.chain(role: "AssetHub", cacheKey: "a")
        await caches.sync([Self.people(cacheKey: "a"), assetHub])
        try await caches.seed(metadataFor: ["People", "AssetHub"])

        await caches.sync([Self.people(cacheKey: "a"), assetHub])
        let afterRelaunch = try await caches.cachedMetadata()
        await caches.sync([Self.people(cacheKey: "b"), assetHub])
        let afterMove = try await caches.cachedMetadata()

        #expect(afterRelaunch == ["AssetHub", "People"])
        #expect(afterMove == ["AssetHub"])
    }

    /// No later sync names a chain the stack does not have, so metadata left under its id would stay on the phone for
    /// good.
    @Test
    func aRemovedChainLosesItsMetadata() async throws {
        let caches = Fixture()
        let removed = Self.chain(role: "Removed", cacheKey: "a")
        await caches.sync([Self.people(cacheKey: "a"), removed])
        try await caches.seed(metadataFor: ["People", "Removed"])

        await caches.sync([Self.people(cacheKey: "a")])

        #expect(try await caches.cachedMetadata() == ["People"])
    }

    /// Saving a moved chain over caches that are still there would let the wallet read the old chain's data under its
    /// id. So a failed delete keeps the chains as they are and stores no key. The sync fails, so it is retried.
    @Test
    func aFailedDeleteKeepsTheChainsAndStoresNoKey() async throws {
        let caches = Fixture()
        try await caches.seed(metadataFor: ["People"])
        caches.runtimeMetadata.failsSaves = true

        let event = await caches.sync([Self.people(cacheKey: "a")])
        let savedAfterFailure = try await caches.savedChainIds()
        caches.runtimeMetadata.failsSaves = false
        await caches.sync([Self.people(cacheKey: "a")])

        #expect(event is ChainSyncDidFail)
        #expect(savedAfterFailure == [])
        #expect(try await caches.savedChainIds() == ["People"])
        #expect(try await caches.cachedMetadata() == [])
    }

    /// If the chains cannot be saved, the old ones stay in the database and can fill the caches again. So no key is
    /// stored, and the next sync drops the caches before it saves the moved chain.
    @Test
    func aFailedSaveStoresNoKey() async throws {
        let caches = Fixture()
        await caches.sync([Self.people(cacheKey: "a")])
        caches.chains.failsSaves = true
        await caches.sync([Self.people(cacheKey: "b")])
        try await caches.seed(metadataFor: ["People"])
        caches.chains.failsSaves = false

        await caches.sync([Self.people(cacheKey: "b")])

        #expect(try await caches.cachedMetadata() == [])
    }

    /// When the chains cannot be read the sync keeps the ones it has, which still match their caches.
    @Test
    func aFailedReadDropsNoCache() async throws {
        let caches = Fixture()
        try await caches.seed(metadataFor: ["People"])
        caches.source.errorToThrow = StackChainsSourceError.noStackServices

        await caches.sync([Self.people(cacheKey: "a")])

        #expect(try await caches.cachedMetadata() == ["People"])
    }
}

private struct Fixture {
    let runtimeMetadata = FailingRepository<RuntimeMetadataItem>()
    let source = MockStackChainsSource()
    let chains = FailingRepository<ChainModel>()
    private let settings = InMemorySettingsManager()

    /// Runs one sync of `stackChains` to its end, failed or not, and no retry.
    @discardableResult
    func sync(_ stackChains: [HostChain]) async -> EventProtocol {
        source.chainsToReturn = stackChains.map { chain in
            StackChain(
                hostChain: chain,
                model: ChainMock.makeRemoteChain(id: chain.role, name: chain.role)
            )
        }
        let eventCenter = MockEventCenter()
        let service = ChainSyncService(
            chainsSource: source,
            chainConverter: ChainModelConverter(),
            repository: AnyDataProviderRepository(chains),
            runtimeSyncService: .storing(in: runtimeMetadata),
            settings: settings,
            eventCenter: eventCenter,
            operationQueue: OperationManagerFacade.sharedDefaultQueue,
            logger: MockLogger()
        )
        service.syncUpChains()
        let event = await eventCenter.waitForEvent { $0 is ChainSyncDidComplete || $0 is ChainSyncDidFail }
        service.throttle()
        return event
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
    }

    /// The ids of the chains with stored metadata.
    func cachedMetadata() async throws -> Set<String> {
        try await Set(runtimeMetadata.fetchAllOperation(with: .init()).asyncExecute().map(\.chain))
    }
}

/// Items held in memory whose saves fail while the flag is set.
private final class FailingRepository<Model: Operation_iOS.Identifiable>: DataProviderRepositoryProtocol,
    @unchecked Sendable {
    var failsSaves = false
    private let items = InMemoryDataProviderRepository<Model>()

    func fetchOperation(
        by modelIdClosure: @escaping () throws -> String,
        options: RepositoryFetchOptions
    ) -> BaseOperation<Model?> {
        items.fetchOperation(by: modelIdClosure, options: options)
    }

    func fetchAllOperation(with options: RepositoryFetchOptions) -> BaseOperation<[Model]> {
        items.fetchAllOperation(with: options)
    }

    func fetchOperation(
        by request: RepositorySliceRequest,
        options: RepositoryFetchOptions
    ) -> BaseOperation<[Model]> {
        items.fetchOperation(by: request, options: options)
    }

    func saveOperation(
        _ updateModelsBlock: @escaping () throws -> [Model],
        _ deleteIdsBlock: @escaping () throws -> [String]
    ) -> BaseOperation<Void> {
        failsSaves
            ? .createWithError(BaseOperationError.unexpectedDependentResult)
            : items.saveOperation(updateModelsBlock, deleteIdsBlock)
    }

    func replaceOperation(_ newModelsBlock: @escaping () throws -> [Model]) -> BaseOperation<Void> {
        items.replaceOperation(newModelsBlock)
    }

    func fetchCountOperation() -> BaseOperation<Int> {
        items.fetchCountOperation()
    }

    func deleteAllOperation() -> BaseOperation<Void> {
        items.deleteAllOperation()
    }
}

private extension ChainSyncServiceCachesTests {
    static func people(cacheKey: String) -> HostChain {
        chain(role: "People", cacheKey: cacheKey)
    }

    static func chain(role: String, cacheKey: String) -> HostChain {
        HostChain(role: role, genesisHash: Data(count: 32), rpc: [], cacheKey: cacheKey)
    }
}
