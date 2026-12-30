@testable import polkadot_app
import Foundation
import MessageExchangeKit
import Operation_iOS
import StatementStore
import SubstrateSdk
import Testing
import TrUAPIHost

@Suite(.timeLimit(.minutes(1)))
struct DeviceSyncServiceTests {
    private let storage = UserDataStorageTestFacade()

    private var checkpoints: AnyDataProviderRepository<Chat.DeviceSyncCheckpoint> {
        storage.makeRepo(mapper: DeviceSyncCheckpointMapper())
    }

    @Test("Accepted offer id is persisted by the service")
    func acceptedOfferIdIsPersisted() async throws {
        let peerAccountId = Data(repeating: 2, count: 32)
        let service = makeService()
        let persistenceHandler = await service.makeOfferIdPersistenceHandler(for: peerAccountId)

        let sourceTransport = MockDeviceSyncMessageTransport()
        let initiator = DeviceSyncSignalingSession(
            transport: sourceTransport,
            role: .initiator,
            peerLogger: MockLogger()
        )
        try await initiator.send([.offer(SdpCoderTests.validOfferSdp)])
        let encodedOffer = try #require(sourceTransport.sentMessages.first)
        let offer = try Chat.DeviceSyncSignalingEnvelope(
            scaleDecoder: ScaleDecoder(data: encodedOffer)
        )

        let acceptor = DeviceSyncSignalingSession(
            transport: MockDeviceSyncMessageTransport(),
            role: .acceptor,
            offerIdHandler: persistenceHandler,
            peerLogger: MockLogger()
        )
        await acceptor.handleIncomingEnvelopes([offer])

        // An offer alone must not advance the checkpoint before any acknowledgement.
        let saved = try await checkpoints.fetchAllOperation(with: .init()).asyncExecute()
        #expect(saved == [
            Chat.DeviceSyncCheckpoint(
                identifier: peerAccountId.toHex(),
                outgoingUpdateTime: nil,
                lastSyncOfferId: offer.offerId
            )
        ])
        #expect(await acceptor.currentOfferId() == offer.offerId)
    }

    @Test("Device snapshots reconcile peer engine membership")
    func deviceSnapshotsReconcilePeerEngines() async {
        let peerAccountId = Data(repeating: 2, count: 32)
        let pairedHosts = MockPairedHosts()
        let engine = MockDeviceSyncPeerEngine()
        let service = makeService(pairedHosts: pairedHosts) { _, _ in engine }
        await service.setup(configuration: makeConfiguration())

        pairedHosts.send([.desktop(accountId: peerAccountId)])
        await engine.waitUntilStarted()
        pairedHosts.send([])
        await engine.waitUntilDisposalStarts()

        #expect(await engine.isDisposed)
        await service.throttle()
    }

    @Test("Sync startup keeps only the checkpoints of paired hosts")
    func checkpointsOfUnpairedHostsAreForgotten() async throws {
        let account = Data(repeating: 2, count: 32)
        let host = PairedHost.desktop(accountId: account)
        let kept = Chat.DeviceSyncCheckpoint(identifier: account.toHex(), outgoingUpdateTime: 7, lastSyncOfferId: nil)
        let removed = Chat.DeviceSyncCheckpoint(
            identifier: Data(repeating: 3, count: 32).toHex(),
            outgoingUpdateTime: 8,
            lastSyncOfferId: nil
        )
        try await checkpoints.saveOperation({ [kept, removed] }, { [] }).asyncExecute()
        let pairedHosts = MockPairedHosts(hosts: [host])
        let service = makeService(pairedHosts: pairedHosts)
        await service.setup(configuration: makeConfiguration())

        pairedHosts.send([host])
        let remaining = try await storage.subscribeSnapshot(mapper: AnyCoreDataMapper(DeviceSyncCheckpointMapper()))
            .first { $0.count == 1 }

        #expect(remaining == [kept])
        await service.throttle()
    }

    @Test("A new encryption key on the same account starts a fresh sync")
    func replacementHostStartsWithoutThePreviousCheckpoint() async throws {
        let account = Data(repeating: 2, count: 32)
        let host = PairedHost.desktop(accountId: account)
        var replacement = host
        replacement.peer.encryptionPublicKey = Data(repeating: 5, count: 32)
        let pairedHosts = MockPairedHosts()
        let engines = DeviceSyncTestEventRecorder<MockDeviceSyncPeerEngine>()
        let service = makeService(pairedHosts: pairedHosts) { _, _ in
            let engine = MockDeviceSyncPeerEngine()
            engines.record(engine)
            return engine
        }
        await service.setup(configuration: makeConfiguration())
        pairedHosts.send([host])
        let original = await engines.waitForCount(1)[0]
        await original.waitUntilStarted()
        let progress = Chat.DeviceSyncCheckpoint(
            identifier: account.toHex(),
            outgoingUpdateTime: 7,
            lastSyncOfferId: "previous"
        )
        try await checkpoints.saveOperation({ [progress] }, { [] }).asyncExecute()

        pairedHosts.send([replacement])
        let next = await engines.waitForCount(2)[1]
        await next.waitUntilStarted()

        #expect(await original.isDisposed)
        #expect(try await checkpoints.fetchCountOperation().asyncExecute() == 0)
        await service.throttle()
    }

    @Test("A cancelled foreground start cannot tear down the current sync")
    func cancelledSetupKeepsActivePeer() async {
        let first = PairedHost.desktop(accountId: Data(repeating: 2, count: 32))
        let second = PairedHost.desktop(accountId: Data(repeating: 3, count: 32))
        let pairedHosts = MockPairedHosts()
        let firstEngine = MockDeviceSyncPeerEngine()
        let (starts, continuation) = AsyncStream.makeStream(of: Data.self)
        let service = makeService(pairedHosts: pairedHosts) { accountId, _ in
            let engine = accountId == first.peer.statementAccountId ? firstEngine : MockDeviceSyncPeerEngine()
            Task {
                await engine.waitUntilStarted()
                continuation.yield(accountId)
                await engine.waitUntilDisposalStarts()
                continuation.finish()
            }
            return engine
        }
        var started = starts.makeAsyncIterator()
        let configuration = makeConfiguration()
        await service.setup(configuration: configuration)
        pairedHosts.send([first])
        #expect(await started.next() == first.peer.statementAccountId)

        await Task {
            withUnsafeCurrentTask { $0?.cancel() }
            await service.setup(configuration: configuration)
        }.value

        pairedHosts.send([first, second])
        #expect(await started.next() == second.peer.statementAccountId)
        #expect(await !firstEngine.isDisposed)
        await service.throttle()
    }

    @Test("Throttle during a device update cannot strand a peer engine")
    func throttleDuringDevicesUpdateDisposesEveryEngine() async {
        let firstPeer = Data(repeating: 2, count: 32)
        let secondPeer = Data(repeating: 3, count: 32)
        let pairedHosts = MockPairedHosts()
        let disposalGate = DeviceSyncCancellationGate()
        let firstEngine = MockDeviceSyncPeerEngine(disposalGate: disposalGate)
        let secondEngine = MockDeviceSyncPeerEngine()
        let service = makeService(pairedHosts: pairedHosts) { peerAccountId, _ in
            peerAccountId == firstPeer ? firstEngine : secondEngine
        }
        await service.setup(configuration: makeConfiguration())

        pairedHosts.send([.desktop(accountId: firstPeer)])
        await firstEngine.waitUntilStarted()
        pairedHosts.send([.desktop(accountId: secondPeer)])
        await secondEngine.waitUntilStarted()
        await firstEngine.waitUntilDisposalStarts()

        await service.throttle()

        #expect(await firstEngine.isDisposed)
        #expect(await secondEngine.isDisposed)
    }
}

private extension DeviceSyncServiceTests {
    func makeService(
        pairedHosts: MockPairedHosts = MockPairedHosts(),
        peerEngineFactory: @escaping DeviceSyncService.PeerEngineFactory = { _, _ in MockDeviceSyncPeerEngine() }
    ) -> DeviceSyncService {
        DeviceSyncService(
            ownStatementAccountId: Data(repeating: 1, count: 32),
            ownSignKeyIds: [],
            pairedHosts: pairedHosts,
            configFactory: MockDeviceSyncWebRTCConfigFactory(),
            remoteContactResolver: MockRemoteContactResolver(result: .success(nil)),
            storageFacade: storage,
            logger: MockLogger(),
            peerEngineFactory: peerEngineFactory
        )
    }

    func makeConfiguration() -> DeviceSyncServiceConfiguration {
        DeviceSyncServiceConfiguration(
            connection: MockStatementStore(),
            signerManager: ClosureSignerManager { _ in fatalError("Signer is not used") },
            encryptionManager: ClosureEncryptionManager { _ in fatalError("Encryption is not used") },
            ownSignKeyId: "sign-key",
            ownEncryptionKeyId: "encryption-key"
        )
    }
}
