@testable import polkadot_app
import Foundation
import MessageExchangeKit
import StatementStore
import SubstrateSdk
import Testing
import TrUAPIHost

@Suite(.timeLimit(.minutes(1)))
struct DeviceSyncServiceTests {
    @Test("Accepted offer id is persisted by the service")
    func acceptedOfferIdIsPersisted() async throws {
        let peerAccountId = Data(repeating: 2, count: 32)
        let repositoryFactory = MockLastSyncOfferIdRepositoryFactory()
        let service = DeviceSyncService(
            ownStatementAccountId: Data(repeating: 1, count: 32),
            ownSignKeyIds: [],
            pairedHosts: MockPairedHosts(),
            configFactory: MockDeviceSyncWebRTCConfigFactory(),
            remoteContactResolver: MockRemoteContactResolver(result: .success(nil)),
            storageDependencies: .init(
                contactRepositoryFactory: MockChatContactRepositoryFactory(),
                chatRepositoryFactory: MockChatRepositoryFactory(),
                messageRepositoryFactory: MockChatMessageRepositoryFactory(),
                removedChatRepositoryFactory: MockRemovedChatRepositoryFactory(),
                lastSyncOfferIdRepositoryFactory: repositoryFactory
            ),
            logger: MockLogger()
        )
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

        let savedUpdate = await repositoryFactory.waitForSavedUpdate()
        #expect(savedUpdate.statementAccountId == peerAccountId)
        #expect(savedUpdate.lastSyncOfferId == offer.offerId)
        #expect(await acceptor.currentOfferId() == offer.offerId)
    }

    @Test("Device snapshots reconcile peer engine membership")
    func deviceSnapshotsReconcilePeerEngines() async {
        let peerAccountId = Data(repeating: 2, count: 32)
        let pairedHosts = MockPairedHosts()
        let engine = MockDeviceSyncPeerEngine()
        let service = DeviceSyncService(
            ownStatementAccountId: Data(repeating: 1, count: 32),
            ownSignKeyIds: [],
            pairedHosts: pairedHosts,
            configFactory: MockDeviceSyncWebRTCConfigFactory(),
            storageDependencies: .init(checkpointRepositoryFactory: MockDeviceSyncCheckpointRepositoryFactory()),
            peerEngineFactory: { _, _ in engine }
        )
        await service.setup(configuration: makeConfiguration())

        pairedHosts.send([.desktop(accountId: peerAccountId)])
        await engine.waitUntilStarted()
        pairedHosts.send([])
        await engine.waitUntilDisposalStarts()

        #expect(await engine.isDisposed)
        await service.throttle()
    }

    /// A host that pairs again would otherwise resume from the sync state of its earlier pairing
    /// and never receive what was sent before it.
    @Test("Only paired hosts keep their checkpoint")
    func checkpointsOfUnpairedHostsAreForgotten() async throws {
        let pairedPeer = Data(repeating: 2, count: 32)
        let laterPeer = Data(repeating: 3, count: 32)
        let keptCheckpoint = Chat.DeviceSyncCheckpoint(
            statementAccountId: pairedPeer,
            outgoingUpdateTime: 7,
            lastSyncOfferId: nil
        )
        let checkpoints = MockDeviceSyncCheckpointRepositoryFactory()
        try await checkpoints.save([
            keptCheckpoint,
            Chat.DeviceSyncCheckpoint(
                statementAccountId: laterPeer,
                outgoingUpdateTime: 8,
                lastSyncOfferId: nil
            )
        ])
        let pairedHosts = MockPairedHosts()
        let firstEngine = MockDeviceSyncPeerEngine()
        let laterEngine = MockDeviceSyncPeerEngine()
        let service = DeviceSyncService(
            ownStatementAccountId: Data(repeating: 1, count: 32),
            ownSignKeyIds: [],
            pairedHosts: pairedHosts,
            configFactory: MockDeviceSyncWebRTCConfigFactory(),
            storageDependencies: .init(checkpointRepositoryFactory: checkpoints),
            peerEngineFactory: { peerAccountId, _ in
                peerAccountId == pairedPeer ? firstEngine : laterEngine
            }
        )
        await service.setup(configuration: makeConfiguration())

        pairedHosts.send([.desktop(accountId: pairedPeer)])
        await firstEngine.waitUntilStarted()
        // An update is handled once the one before it is over, cleanup included.
        pairedHosts.send([.desktop(accountId: pairedPeer), .desktop(accountId: laterPeer)])
        await laterEngine.waitUntilStarted()

        #expect(try await checkpoints.fetchAll() == [keptCheckpoint])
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
        let service = DeviceSyncService(
            ownStatementAccountId: Data(repeating: 1, count: 32),
            ownSignKeyIds: [],
            pairedHosts: pairedHosts,
            configFactory: MockDeviceSyncWebRTCConfigFactory(),
            storageDependencies: .init(checkpointRepositoryFactory: MockDeviceSyncCheckpointRepositoryFactory()),
            peerEngineFactory: { peerAccountId, _ in
                peerAccountId == firstPeer ? firstEngine : secondEngine
            }
        )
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
