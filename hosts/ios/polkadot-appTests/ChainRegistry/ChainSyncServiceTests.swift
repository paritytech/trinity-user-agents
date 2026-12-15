import Foundation
import Operation_iOS
import StructuredConcurrency
import Testing
import ChainRegistry
import EventCenter

@testable import polkadot_app

@Suite("ChainSyncService Tests", .timeLimit(.minutes(1)))
struct ChainSyncServiceTests {
    // MARK: - SUTModel

    struct SUTModel {
        let service: ChainSyncService
        let repository: AnyDataProviderRepository<ChainModel>
        let eventCenter: MockEventCenter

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
        remoteChains: [RemoteChainModel]? = nil,
        remoteError: Error? = nil,
        chainsSource: RemoteChainsProviding? = nil
    ) async throws -> SUTModel {
        let storageFacade = SubstrateStorageTestFacade()
        let mapper = ChainModelMapper()
        let chainRepository: CoreDataRepository<ChainModel, CDChain> =
            storageFacade.createRepository(mapper: AnyCoreDataMapper(mapper))
        let repository = AnyDataProviderRepository(chainRepository)

        let remoteConfig = MockRemoteConfigManager()
        remoteConfig.chainsToReturn = remoteChains ?? []
        remoteConfig.errorToThrow = remoteError

        let eventCenter = MockEventCenter()

        // Seed local chains
        if !localChains.isEmpty {
            try await repository.saveOperation({ localChains }, { [] }).asyncExecute()
        }

        let service = ChainSyncService(
            chainsSource: chainsSource ?? remoteConfig,
            chainConverter: ChainModelConverter(),
            repository: repository,
            eventCenter: eventCenter,
            operationQueue: OperationManagerFacade.sharedDefaultQueue,
            logger: MockLogger()
        )

        return SUTModel(
            service: service,
            repository: repository,
            eventCenter: eventCenter
        )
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

        let sut = try await makeSUT(
            localChains: [local1, local2],
            remoteError: NSError(domain: "test", code: -1)
        )

        sut.service.syncUpChains()
        let result = try await sut.awaitSyncComplete()

        // When remote fails, mapping falls back to localModels as newOrUpdated
        #expect(result.newOrUpdatedChains.count == 2)
        #expect(result.removedChains.isEmpty)

        let stored = try await sut.fetchAll()
        #expect(stored.count == 2)
    }

    // MARK: - Stack Chain Config

    /// The core usually reads the payment asset after the launch sync ended, and nothing else syncs the chains again
    /// before the next launch, so the change has to start a sync itself.
    @Test("Syncs at once when the stack's chain config changes between syncs")
    func syncsAChainConfigChangeBetweenSyncs() async throws {
        let (before, after) = Self.chainBeforeAndAfterTheChange()
        let source = ChangingChainsSource(listing: [before])
        let sut = try await makeSUT(chainsSource: source)
        sut.service.syncUpChains()
        _ = try await sut.awaitSyncComplete()
        while sut.service.getIsSyncing() {
            try await Task.sleep(for: .milliseconds(10))
        }

        source.list([after])
        sut.eventCenter.notify(with: StackChainConfigChanged())

        _ = await sut.awaitSyncComplete(saving: after)
        #expect(try await sut.fetchAll().map(\.name) == [after.name])
    }

    /// A sync that read the chain config before the change saves the old one. The chains sync again once it ends,
    /// or the change would wait for the next launch.
    @Test("Syncs again after a running sync when the stack's chain config changes during it")
    func syncsAChainConfigChangeAfterTheRunningSync() async throws {
        let (before, after) = Self.chainBeforeAndAfterTheChange()
        let source = ChangingChainsSource(listing: [before])
        source.holdNextRead()
        let sut = try await makeSUT(chainsSource: source)
        sut.service.syncUpChains()

        source.list([after])
        sut.eventCenter.notify(with: StackChainConfigChanged())
        source.releaseHeldRead()

        _ = await sut.awaitSyncComplete(saving: after)
        #expect(try await sut.fetchAll().map(\.name) == [after.name])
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
    func awaitSyncComplete(saving chain: RemoteChainModel) async -> EventProtocol {
        await eventCenter.waitForEvent { event in
            (event as? ChainSyncDidComplete)?.newOrUpdatedChains.contains { $0.name == chain.name } == true
        }
    }
}

/// Answers each sync with the chains it lists when the sync starts, as a sync that read the chain config before a
/// change does, and can hold a sync's read until the test releases it.
private final class ChangingChainsSource: RemoteChainsProviding, @unchecked Sendable {
    private let lock = NSLock()
    private let release = DispatchSemaphore(value: 0)
    private var listed: [RemoteChainModel]
    private var holdsNextRead = false

    init(listing chains: [RemoteChainModel]) {
        listed = chains
    }

    func list(_ chains: [RemoteChainModel]) {
        lock.withLock { listed = chains }
    }

    func holdNextRead() {
        lock.withLock { holdsNextRead = true }
    }

    func releaseHeldRead() {
        release.signal()
    }

    func asyncWaitChains() -> CompoundOperationWrapper<[RemoteChainModel]> {
        let (chains, held) = lock.withLock {
            defer { holdsNextRead = false }
            return (listed, holdsNextRead)
        }
        let read = ClosureOperation<[RemoteChainModel]> { [release] in
            if held {
                release.wait()
            }
            return chains
        }
        return CompoundOperationWrapper(targetOperation: read)
    }
}
