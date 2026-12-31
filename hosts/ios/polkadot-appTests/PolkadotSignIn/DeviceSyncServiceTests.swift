@testable import polkadot_app
import Foundation
import MessageExchangeKit
import StatementStore
import Testing
import TrUAPIHost

@Suite(.timeLimit(.minutes(1)))
struct DeviceSyncServiceTests {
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

    @Test("Re-pairing the same account replaces its engine even when the keys match", arguments: [false, true])
    func replacementHostStartsFresh(changeEncryptionKey: Bool) async {
        let account = Data(repeating: 2, count: 32)
        let host = PairedHost.desktop(accountId: account)
        var replacement = PairedHost.desktop(accountId: account, pairingId: 2)
        if changeEncryptionKey {
            replacement.peer.encryptionPublicKey = Data(repeating: 5, count: 32)
        }
        let other = PairedHost.desktop(accountId: Data(repeating: 3, count: 32), pairingId: 3)
        let pairedHosts = MockPairedHosts()
        let engines = DeviceSyncTestEventRecorder<MockDeviceSyncPeerEngine>()
        let otherEngine = MockDeviceSyncPeerEngine()
        let service = makeService(pairedHosts: pairedHosts) { accountId, _ in
            guard accountId == account else { return otherEngine }
            let engine = MockDeviceSyncPeerEngine()
            engines.record(engine)
            return engine
        }
        await service.setup(configuration: makeConfiguration())
        pairedHosts.send([host])
        let original = await engines.waitForCount(1)[0]
        await original.waitUntilStarted()

        pairedHosts.send([replacement])
        pairedHosts.send([replacement, other])
        await otherEngine.waitUntilStarted()

        #expect(await original.isDisposed)
        #expect(engines.snapshot.count == 2)
        await service.throttle()
    }

    @Test("A cancelled foreground start cannot tear down the current sync")
    func cancelledSetupKeepsActivePeer() async {
        let first = PairedHost.desktop(accountId: Data(repeating: 2, count: 32))
        let second = PairedHost.desktop(accountId: Data(repeating: 3, count: 32), pairingId: 2)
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
        pairedHosts.send([.desktop(accountId: secondPeer, pairingId: 2)])
        await secondEngine.waitUntilStarted()
        await firstEngine.waitUntilDisposalStarts()

        await service.throttle()

        #expect(await firstEngine.isDisposed)
        #expect(await secondEngine.isDisposed)
    }
}

private extension DeviceSyncServiceTests {
    func makeService(
        pairedHosts: MockPairedHosts,
        peerEngineFactory: @escaping DeviceSyncService.PeerEngineFactory
    ) -> DeviceSyncService {
        DeviceSyncService(
            ownStatementAccountId: Data(repeating: 1, count: 32),
            ownSignKeyIds: [],
            pairedHosts: pairedHosts,
            configFactory: MockDeviceSyncWebRTCConfigFactory(),
            remoteContactResolver: MockRemoteContactResolver(result: .success(nil)),
            storageFacade: UserDataStorageTestFacade(),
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
