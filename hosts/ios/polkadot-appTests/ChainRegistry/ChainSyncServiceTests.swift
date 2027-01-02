import Foundation
import Operation_iOS
import StructuredConcurrency
import Testing
import ChainRegistry
import EventCenter
import Combine
import Keystore_iOS
import TrUAPIHost

@testable import polkadot_app

@Suite("ChainSyncService Tests", .timeLimit(.minutes(1)))
struct ChainSyncServiceTests {
    // MARK: - SUTModel

    struct SUTModel {
        let service: ChainSyncService
        let source: MockStackChainsSource
        let repository: AnyDataProviderRepository<ChainModel>
        let eventCenter: MockEventCenter
        let logger: MockLogger
        let store: CoreRemoteConfigStore

        func fetchAll() async throws -> [ChainModel] {
            try await repository.fetchAllOperation(with: .init()).asyncExecute()
        }

        func awaitSyncComplete() async throws -> ChainSyncDidComplete {
            let event = await eventCenter.waitForEvent { $0 is ChainSyncDidComplete }

            return try #require(event as? ChainSyncDidComplete)
        }

        func awaitSyncEvent() async -> EventProtocol {
            await eventCenter.waitForEvent { $0 is ChainSyncDidComplete || $0 is ChainSyncDidFail }
        }
    }

    // MARK: - Helpers

    private func makeSUT(
        localChains: [ChainModel] = [],
        remoteChains: [RemoteChainModel] = [],
        store: CoreRemoteConfigStore = .open(storage: nil)
    ) async throws -> SUTModel {
        let storageFacade = SubstrateStorageTestFacade()
        let mapper = ChainModelMapper()
        let chainRepository: CoreDataRepository<ChainModel, CDChain> =
            storageFacade.createRepository(mapper: AnyCoreDataMapper(mapper))
        let repository = AnyDataProviderRepository(chainRepository)

        let json = try String(decoding: JSONEncoder().encode(remoteChains), as: UTF8.self)
        store.forwardRemoteValues { $0 == "chains_v2" ? json : nil }
        let source = MockStackChainsSource()

        let eventCenter = MockEventCenter()
        let logger = MockLogger()

        // Seed local chains
        if !localChains.isEmpty {
            try await repository.saveOperation({ localChains }, { [] }).asyncExecute()
        }

        let service = ChainSyncService(
            chainsSource: source,
            coreRemoteConfig: store,
            chainConverter: ChainModelConverter(),
            repository: repository,
            runtimeSyncService: .storing(in: InMemoryDataProviderRepository<RuntimeMetadataItem>()),
            settings: InMemorySettingsManager(),
            eventCenter: eventCenter,
            operationQueue: OperationManagerFacade.sharedDefaultQueue,
            logger: logger
        )

        return SUTModel(
            service: service,
            source: source,
            repository: repository,
            eventCenter: eventCenter,
            logger: logger,
            store: store
        )
    }

    @Test("An override during a sync is applied next and clearing it uses the latest Firebase chains")
    func chainsChangeDuringSync() async throws {
        let storage = try TestCoreStorage()
        let initial = ChainMock.makeRemoteChain(name: "Initial")
        let sut = try await makeSUT(remoteChains: [initial], store: storage.open())
        let ready = CurrentValueSubject<Bool, Never>(false)
        sut.service.observeConfig(ready)
        #expect(!sut.service.getIsSyncing())
        sut.source.onRead = { [store = sut.store] in
            try? store.setOverride(key: .chainsV2, value: .text("[]"))
        }
        ready.send(true)

        _ = await sut.eventCenter.waitForEvent {
            ($0 as? ChainSyncDidComplete)?.removedChains.first?.chainId == initial.chainId
        }

        await sut.service.waitForPendingWrites()
        sut.source.onRead = {}
        let updated = ChainMock.makeRemoteChain(name: "Updated")
        let json = try String(decoding: JSONEncoder().encode([updated]), as: UTF8.self)
        sut.store.forwardRemoteValues { $0 == "chains_v2" ? json : nil }
        ready.send(true)
        #expect(!sut.service.getIsSyncing())
        try sut.store.clearOverrides()
        _ = await sut.eventCenter.waitForEvent {
            ($0 as? ChainSyncDidComplete)?.newOrUpdatedChains.first?.chainId == updated.chainId
        }
        #expect(try await sut.fetchAll().map(\.chainId) == [updated.chainId])
    }

    @Test("Only a fresh configuration can rebuild the same chains after factory reset")
    func resetDuringSync() async throws {
        let chain = ChainMock.makeRemoteChain(name: "Initial")
        let storage = try TestCoreStorage()
        let sut = try await makeSUT(remoteChains: [chain], store: storage.open())
        let ready = CurrentValueSubject<Bool, Never>(true)
        sut.source.onRead = { ready.send(false) }
        sut.service.observeConfig(ready)

        await sut.service.waitForPendingWrites()
        sut.source.onRead = {}
        try await sut.repository.saveOperation({ [] }, { [chain.chainId] }).asyncExecute()
        sut.service.syncUpChains()
        #expect(!sut.service.getIsSyncing())
        ready.send(true)
        await sut.service.waitForPendingWrites()
        #expect(try await sut.fetchAll().map(\.chainId) == [chain.chainId])

        try sut.store.setOverride(key: .materialsEnabled, value: .bool(true))
        ready.send(true)
        #expect(!sut.service.getIsSyncing())
    }

    // MARK: - Create (New Chains)

    @Test("Adds new chains when local is empty")
    func addsNewChainsWhenLocalIsEmpty() async throws {
        let remote1 = ChainMock.makeRemoteChain(name: "Polkadot")
        let remote2 = ChainMock.makeRemoteChain(name: "Kusama")

        let sut = try await makeSUT(remoteChains: [remote1, remote2])

        sut.service.syncUpChains()
        let result = try await sut.awaitSyncComplete()

        #expect(result.newOrUpdatedChains.count == 2)

        let stored = try await sut.fetchAll()
        #expect(stored.contains { $0.chainId == remote1.chainId })
        #expect(stored.contains { $0.chainId == remote2.chainId })
    }

    @Test("Adds only new chain when one already exists locally")
    func addsOnlyNewChain() async throws {
        let remote1 = ChainMock.makeRemoteChain(name: "Polkadot")
        let remote2 = ChainMock.makeRemoteChain(name: "Kusama")
        let localChain = ChainMock.makeChainModel(from: remote1, order: 0)

        let sut = try await makeSUT(
            localChains: [localChain],
            remoteChains: [remote1, remote2]
        )

        sut.service.syncUpChains()
        let result = try await sut.awaitSyncComplete()

        #expect(result.newOrUpdatedChains.contains { $0.chainId == remote2.chainId })

        let stored = try await sut.fetchAll()
        #expect(stored.count == 2)
    }

    // MARK: - Update Chains

    @Test("Updates chain when remote model changes")
    func updatesChain() async throws {
        let chainId = ChainMock.randomChainId()
        let remote = ChainMock.makeRemoteChain(id: chainId, name: "Polkadot")
        let localChain = ChainMock.makeChainModel(from: remote, order: 0)
        let updatedRemote = ChainMock.makeRemoteChain(id: chainId, name: "Polkadot Updated")

        let sut = try await makeSUT(
            localChains: [localChain],
            remoteChains: [updatedRemote]
        )

        sut.service.syncUpChains()
        let result = try await sut.awaitSyncComplete()

        #expect(result.newOrUpdatedChains.count == 1)
        #expect(result.newOrUpdatedChains.first?.name == "Polkadot Updated")

        let stored = try await sut.fetchAll()
        #expect(stored.first?.name == "Polkadot Updated")
    }

    @Test("Skips chain when remote model is identical")
    func skipsUnchangedChain() async throws {
        let remote = ChainMock.makeRemoteChain(name: "Polkadot")
        let localChain = ChainMock.makeChainModel(from: remote, order: 0)

        let sut = try await makeSUT(
            localChains: [localChain],
            remoteChains: [remote]
        )

        sut.service.syncUpChains()
        let result = try await sut.awaitSyncComplete()

        #expect(result.newOrUpdatedChains.isEmpty)
    }

    // MARK: - Remove Chains

    @Test("Removes chains not present in remote")
    func removesMissingChains() async throws {
        let remoteKept = ChainMock.makeRemoteChain(name: "Polkadot")
        let remoteRemoved = ChainMock.makeRemoteChain(name: "Old Chain")

        let localKept = ChainMock.makeChainModel(from: remoteKept, order: 0)
        let localRemoved = ChainMock.makeChainModel(from: remoteRemoved, order: 1)

        let sut = try await makeSUT(
            localChains: [localKept, localRemoved],
            remoteChains: [remoteKept]
        )

        sut.service.syncUpChains()
        let result = try await sut.awaitSyncComplete()

        #expect(result.removedChains.count == 1)
        #expect(result.removedChains.first?.chainId == remoteRemoved.chainId)

        let stored = try await sut.fetchAll()
        #expect(stored.count == 1)
        #expect(stored.first?.chainId == remoteKept.chainId)
    }

    @Test("Removes all local chains when remote is empty")
    func removesAllWhenRemoteEmpty() async throws {
        let remote1 = ChainMock.makeRemoteChain(name: "Old 1")
        let remote2 = ChainMock.makeRemoteChain(name: "Old 2")

        let local1 = ChainMock.makeChainModel(from: remote1, order: 0)
        let local2 = ChainMock.makeChainModel(from: remote2, order: 1)

        let sut = try await makeSUT(
            localChains: [local1, local2],
            remoteChains: []
        )

        sut.service.syncUpChains()
        let result = try await sut.awaitSyncComplete()

        #expect(result.removedChains.count == 2)

        let stored = try await sut.fetchAll()
        #expect(stored.isEmpty)
    }

    @Test("Does not remove when all local chains exist in remote")
    func noRemovalsWhenAllMatch() async throws {
        let remote = ChainMock.makeRemoteChain(name: "Polkadot")
        let localChain = ChainMock.makeChainModel(from: remote, order: 0)

        let sut = try await makeSUT(
            localChains: [localChain],
            remoteChains: [remote]
        )

        sut.service.syncUpChains()
        let result = try await sut.awaitSyncComplete()

        #expect(result.removedChains.isEmpty)
    }

    // MARK: - Mixed CRUD

    @Test("Handles add, update and remove simultaneously")
    func mixedCRUD() async throws {
        let existingChainId = ChainMock.randomChainId()
        let remoteExisting = ChainMock.makeRemoteChain(id: existingChainId, name: "Polkadot")
        let remoteToRemove = ChainMock.makeRemoteChain(name: "Old")

        let localExisting = ChainMock.makeChainModel(from: remoteExisting, order: 0)
        let localRemoved = ChainMock.makeChainModel(from: remoteToRemove, order: 1)

        let updatedRemoteExisting = ChainMock.makeRemoteChain(id: existingChainId, name: "Polkadot v2")
        let remoteNew = ChainMock.makeRemoteChain(name: "New Chain")

        let sut = try await makeSUT(
            localChains: [localExisting, localRemoved],
            remoteChains: [updatedRemoteExisting, remoteNew]
        )

        sut.service.syncUpChains()
        let result = try await sut.awaitSyncComplete()

        #expect(result.newOrUpdatedChains.count == 2)
        #expect(result.removedChains.count == 1)
        #expect(result.removedChains.first?.chainId == remoteToRemove.chainId)

        let stored = try await sut.fetchAll()
        #expect(stored.count == 2)
        #expect(stored.contains { $0.chainId == existingChainId && $0.name == "Polkadot v2" })
        #expect(stored.contains { $0.chainId == remoteNew.chainId })
    }

    // MARK: - Empty States

    @Test("Empty local and empty remote produces no changes")
    func emptySync() async throws {
        let sut = try await makeSUT()

        sut.service.syncUpChains()
        let result = try await sut.awaitSyncComplete()

        #expect(result.newOrUpdatedChains.isEmpty)
        #expect(result.removedChains.isEmpty)

        let stored = try await sut.fetchAll()
        #expect(stored.isEmpty)
    }

    // MARK: - Order Preservation

    @Test("Preserves remote order as chain order")
    func preservesRemoteOrder() async throws {
        let remote1 = ChainMock.makeRemoteChain(name: "Alpha")
        let remote2 = ChainMock.makeRemoteChain(name: "Beta")
        let remote3 = ChainMock.makeRemoteChain(name: "Gamma")

        let sut = try await makeSUT(remoteChains: [remote1, remote2, remote3])

        sut.service.syncUpChains()
        _ = try await sut.awaitSyncComplete()

        let stored = try await sut.fetchAll().sorted { $0.order < $1.order }
        #expect(stored.count == 3)
        #expect(stored[0].order == 0)
        #expect(stored[0].chainId == remote1.chainId)
        #expect(stored[1].order == 1)
        #expect(stored[1].chainId == remote2.chainId)
        #expect(stored[2].order == 2)
        #expect(stored[2].chainId == remote3.chainId)
    }

    // MARK: - Events

    @Test("Fires ChainSyncDidComplete event on success")
    func firesCompleteEvent() async throws {
        let sut = try await makeSUT()

        sut.service.syncUpChains()
        let event = await sut.awaitSyncEvent()

        #expect(event is ChainSyncDidComplete)
    }

    // MARK: - Remote Config Failure Fallback

    @Test("Falls back to local chains as newOrUpdated when remote fetch fails")
    func fallbackToLocalOnRemoteError() async throws {
        let remote1 = ChainMock.makeRemoteChain(name: "Polkadot")
        let remote2 = ChainMock.makeRemoteChain(name: "Kusama")

        let local1 = ChainMock.makeChainModel(from: remote1, order: 0)
        let local2 = ChainMock.makeChainModel(from: remote2, order: 1)

        let sut = try await makeSUT(localChains: [local1, local2])
        sut.store.forwardRemoteValues { $0 == "chains_v2" ? "malformed" : nil }

        sut.service.syncUpChains()
        let result = try await sut.awaitSyncComplete()

        // When remote fails, mapping falls back to localModels as newOrUpdated
        #expect(result.newOrUpdatedChains.count == 2)
        #expect(result.removedChains.isEmpty)

        let stored = try await sut.fetchAll()
        #expect(stored.count == 2)
    }

    // MARK: - Chains Without An Entry

    /// Without the installed chains the source has no name or assets for a chain whose entry is missing, and the sync
    /// would save it without them.
    @Test("Gives the source the installed chains")
    func givesTheSourceTheInstalledChains() async throws {
        let installed = ChainMock.makeChainModel(from: ChainMock.makeRemoteChain(name: "People"), order: 0)
        let sut = try await makeSUT(localChains: [installed])

        sut.service.syncUpChains()
        _ = try await sut.awaitSyncComplete()

        #expect(sut.source.installedChains == [installed])
    }

    /// Launch passes once the chains of the main and PGAS assets are saved. Saved without the assets, they would open
    /// an app with no chats, no wallet and no Coinage registration instead of the setup error.
    @Test("A new install does not save the chains of the assets it needs until they have an entry")
    func newInstallWaitsForTheAssetsItNeeds() async throws {
        let people = ChainMock.makeRemoteChain(id: AppConfig.Assets.mainAsset.chainId, name: "People")
        let assetHub = ChainMock.makeRemoteChain(id: AppConfig.Assets.pgasAsset.chainId, name: "AssetHub")
        let other = ChainMock.makeRemoteChain(name: "Web3Storage")
        let sut = try await makeSUT()
        sut.source.chainsToReturn = [people, assetHub, other].map { StackChain.stub($0, hasEntry: false) }

        sut.service.syncUpChains()
        _ = try await sut.awaitSyncComplete()

        #expect(try await sut.fetchAll().map(\.name) == ["Web3Storage"])
    }

    // MARK: - Stopping

    /// A stopped sync must neither save nor report, or it would end the sync that replaced it.
    @Test("A sync stopped midway saves nothing, and the next one completes")
    func stoppedSyncSavesNothing() async throws {
        let stopped = ChainMock.makeRemoteChain(name: "Stopped")
        let next = ChainMock.makeRemoteChain(name: "Next")
        let sut = try await makeSUT(remoteChains: [stopped])
        await withCheckedContinuation { continuation in
            sut.source.onRead = { [service = sut.service] in
                service.throttle()
                continuation.resume()
            }
            sut.service.syncUpChains()
        }
        sut.source.onRead = {}
        sut.source.chainsToReturn = [StackChain.stub(next)]

        sut.service.syncUpChains()
        let result = try await sut.awaitSyncComplete()

        #expect(result.newOrUpdatedChains.map(\.name) == ["Next"])
        #expect(try await sut.fetchAll().map(\.name) == ["Next"])
    }

    // MARK: - Stack Chain Facts

    /// The core usually reads the payment asset after the launch sync ended, and nothing else syncs the chains again
    /// before the next launch, so the change has to start a sync itself.
    @Test("Syncs at once when the stack's chain facts change between syncs")
    func syncsAChainFactsChangeBetweenSyncs() async throws {
        let (before, after) = Self.chainBeforeAndAfterTheChange()
        let sut = try await makeSUT(remoteChains: [before])
        sut.service.syncUpChains()
        try await sut.awaitSyncStopped()

        sut.source.chainsToReturn = [StackChain.stub(after)]
        sut.eventCenter.notify(with: StackChainFactsChanged())

        _ = await sut.awaitSyncComplete(saving: after)
        #expect(try await sut.fetchAll().map(\.name) == [after.name])
    }

    /// A sync that read the chain facts before the change saves the old ones. The chains sync again once it ends,
    /// or the change would wait for the next launch.
    @Test("Syncs again after a running sync when the stack's chain facts change during it")
    func syncsAChainFactsChangeAfterTheRunningSync() async throws {
        let (before, after) = Self.chainBeforeAndAfterTheChange()
        let sut = try await makeSUT(remoteChains: [before])
        sut.source.onRead = { [source = sut.source, eventCenter = sut.eventCenter] in
            source.onRead = { source.chainsToReturn = [StackChain.stub(after)] }
            eventCenter.notify(with: StackChainFactsChanged())
        }

        sut.service.syncUpChains()

        _ = await sut.awaitSyncComplete(saving: after)
        #expect(try await sut.fetchAll().map(\.name) == [after.name])
    }

    /// Nothing else syncs an unchanged chain list again, so without a retry a new install would stay at the setup
    /// error.
    @Test("Retries after a failed read of the stack's chain facts")
    func retriesAFailedChainFactsRead() async throws {
        let chain = ChainMock.makeRemoteChain(name: "Polkadot")
        let sut = try await makeSUT(remoteChains: [chain])
        sut.source.errorToThrow = NSError(domain: "chain facts", code: 5)
        sut.source.onRead = { [source = sut.source] in
            source.onRead = { source.errorToThrow = nil }
        }

        sut.service.syncUpChains()

        _ = await sut.awaitSyncComplete(saving: chain)
        #expect(try await sut.fetchAll().map(\.name) == [chain.name])
    }
}

private extension ChainSyncServiceTests {
    static func chainBeforeAndAfterTheChange() -> (RemoteChainModel, RemoteChainModel) {
        let chainId = ChainMock.randomChainId()
        return (
            ChainMock.makeRemoteChain(id: chainId, name: "Polkadot"),
            ChainMock.makeRemoteChain(id: chainId, name: "Polkadot v2")
        )
    }
}

private extension ChainSyncServiceTests.SUTModel {
    /// Returns once the service has stopped syncing, which `BaseSyncService` logs after the completion event.
    func awaitSyncStopped() async throws {
        try await logger.waitForDebug(containing: "Sync completed")
    }

    func awaitSyncComplete(saving chain: RemoteChainModel) async -> EventProtocol {
        await eventCenter.waitForEvent { event in
            (event as? ChainSyncDidComplete)?.newOrUpdatedChains.contains { $0.name == chain.name } == true
        }
    }
}
