@testable import polkadot_app
import Foundation
import Testing
import TrUAPIHost

extension DeviceSyncExchangeTests {
    // MARK: - Outgoing Updates

    @Test("Acknowledging a scan never rewinds the checkpoint after a clock change", arguments: [false, true])
    func outgoingCheckpointAdvancesOnlyAfterAck(clockMovedBack: Bool) async {
        let initialCheckpoint: UInt64? = clockMovedBack ? 1_700_000_001_875 : nil
        let peerAccountId = Data(repeating: 13, count: 32)
        let host = PairedHost.desktop(accountId: peerAccountId, pairingId: 13, pairedAt: 1_700_000_001)
        let older = PairedHost.desktop(accountId: Data(repeating: 12, count: 32))
        let newer = PairedHost.desktop(
            accountId: Data(repeating: 14, count: 32),
            pairingId: 14,
            pairedAt: 1_700_000_002
        )
        let pairedHosts = MockPairedHosts(hosts: [older, host, newer])
        let dataChannel = MockDevicePeerConnectionFlow(startResult: .success(()))

        let session = makeSession(
            peerAccountId: peerAccountId,
            pairingId: host.pairingId,
            initialCheckpoint: initialCheckpoint,
            flow: dataChannel,
            pairedHosts: pairedHosts
        )

        await session.start()
        await dataChannel.sendState(.connected)
        let sentUpdate = await dataChannel.waitForSentUpdate()

        let expected = clockMovedBack ? [host, newer] : [older, host, newer]
        #expect(sentUpdate.entities == [.devices(expected.map(Chat.DeviceSyncWireDevice.init(from:)))])
        #expect(sentUpdate.timePoint == 1_700_000_000_625)
        #expect(pairedHosts.checkpoints.snapshot.isEmpty)

        await dataChannel.emitAck(Chat.DeviceSyncUpdateAck(id: sentUpdate.id))
        let completed = initialCheckpoint ?? sentUpdate.timePoint
        #expect(await pairedHosts.checkpoints.waitForCount(1) == [.advance(13, completed)])

        await session.close()
    }

    @Test("A scan with no changes saves its checkpoint without sending an update")
    func emptyScanAdvancesCheckpoint() async {
        let pairedHosts = MockPairedHosts()
        let flow = MockDevicePeerConnectionFlow(startResult: .success(()))
        let session = makeSession(
            peerAccountId: Data(repeating: 3, count: 32),
            pairingId: 17,
            flow: flow,
            pairedHosts: pairedHosts
        )

        await session.start()
        await flow.sendState(.connected)
        let calls = await pairedHosts.checkpoints.waitForCount(1)
        await session.close()

        #expect(calls == [.advance(17, 1_700_000_000_625)])
        #expect(await flow.sentUpdates.isEmpty)
    }

    @Test("A late acknowledgement for an inactive pairing stops the exchange")
    func inactivePairingFailsExchange() async {
        let accountId = Data(repeating: 3, count: 32)
        let pairedHosts = MockPairedHosts(hosts: [.desktop(accountId: accountId)], checkpoint: .failure(.NotPaired))
        let flow = MockDevicePeerConnectionFlow(startResult: .success(()))
        let failures = DeviceSyncFailureRecorder()
        let session = makeSession(
            peerAccountId: accountId,
            flow: flow,
            failureRecorder: failures,
            pairedHosts: pairedHosts
        )

        await session.start()
        await flow.sendState(.connected)
        let update = await flow.waitForSentUpdate()
        await flow.emitAck(.init(id: update.id))
        let failure = await failures.waitForRecordedFailure()
        await session.close()

        #expect(pairedHosts.checkpoints.snapshot == [.advance(1, update.timePoint)])
        guard case .disconnected = failure.failure else {
            Issue.record("Expected the exchange to disconnect, got \(failure.failure)")
            return
        }
    }

    @Test("Ack timeout retries from the durable checkpoint without closing the connection")
    func ackTimeoutRetriesWithoutClosingConnection() async throws {
        let peerAccountId = Data(repeating: 18, count: 32)
        let pairedHosts = MockPairedHosts(hosts: [
            .desktop(accountId: Data(repeating: 19, count: 32))
        ])
        let dataChannel = MockDevicePeerConnectionFlow(startResult: .success(()))
        let failureRecorder = DeviceSyncFailureRecorder()
        let dateProvider = MockDateProvider()
        let sleeper = ManualDeviceSyncSleeper()

        let session = makeSession(
            peerAccountId: peerAccountId,
            flow: dataChannel,
            failureRecorder: failureRecorder,
            pairedHosts: pairedHosts,
            dateProvider: dateProvider,
            ackTimeout: .seconds(30),
            sleep: { duration in try await sleeper.sleep(for: duration) }
        )

        await session.start()
        await dataChannel.sendState(.connected)
        let sentUpdate = await dataChannel.waitForSentUpdate()
        await sleeper.waitUntilSleeping()
        await dateProvider.advance(by: 30)
        sleeper.advance()

        let updates = await dataChannel.waitForSentUpdateCount(2)
        #expect(updates[1].timePoint == sentUpdate.timePoint + 30_000)
        #expect(updates[1].entities == sentUpdate.entities)
        #expect(pairedHosts.checkpoints.snapshot.isEmpty)
        #expect(await failureRecorder.recordedFailure == nil)
        #expect(await !dataChannel.didClose)
        await session.close()
    }

    @Test("Ack timeout during a blocked multi-chunk push retries without advancing its checkpoint")
    func ackTimeoutDuringBlockedPushPreservesSnapshotAccounting() async throws {
        let peerAccountId = Data(repeating: 31, count: 32)
        let hosts = (1 ... 3).map { index in
            PairedHost.desktop(accountId: Data(repeating: UInt8(index), count: 32), pairingId: PairingId(index))
        }
        let pairedHosts = MockPairedHosts(hosts: hosts)

        let dataChannel = MockDevicePeerConnectionFlow(
            startResult: .success(()),
            suspendUpdateAtIndex: 1
        )
        let sleeper = ManualDeviceSyncSleeper()
        let session = makeSession(
            peerAccountId: peerAccountId,
            flow: dataChannel,
            pairedHosts: pairedHosts,
            ackTimeout: .seconds(30),
            sleep: { duration in try await sleeper.sleep(for: duration) },
            entityChunker: DeviceSyncEntityChunker(maxPayloadSize: 110)
        )

        await session.start()
        await dataChannel.sendState(.connected)
        _ = await dataChannel.waitForSentUpdate()
        await sleeper.waitUntilSleeping()
        await dataChannel.waitUntilSendBlocked()

        sleeper.advance()
        #expect(await sleeper.waitForOutcome() == .completed)

        await dataChannel.resumeBlockedSend()
        let updates = await dataChannel.waitForSentUpdateCount(6)
        #expect(updates.suffix(3).map(\.entities) == updates.prefix(3).map(\.entities))
        #expect(pairedHosts.checkpoints.snapshot.isEmpty)

        for update in updates.suffix(3) {
            await dataChannel.emitAck(Chat.DeviceSyncUpdateAck(id: update.id))
        }

        let sent = try #require(updates.last)
        #expect(await pairedHosts.checkpoints.waitForCount(1) == [.advance(1, sent.timePoint)])
        await session.close()
    }

    @Test("Send update failure notifies failure handler")
    func sendUpdateFailureNotifiesFailureHandler() async throws {
        let peerAccountId = Data(repeating: 21, count: 32)
        let pairedHosts = MockPairedHosts(hosts: [
            .desktop(accountId: Data(repeating: 22, count: 32))
        ])
        let dataChannel = MockDevicePeerConnectionFlow(
            startResult: .success(()),
            sendUpdateResult: .failure(MockDeviceSyncError.sendUpdateFailed)
        )
        let failureRecorder = DeviceSyncFailureRecorder()

        let session = makeSession(
            peerAccountId: peerAccountId,
            flow: dataChannel,
            failureRecorder: failureRecorder,
            pairedHosts: pairedHosts
        )

        await session.start()
        await dataChannel.sendState(.connected)

        let recorded = await failureRecorder.waitForRecordedFailure()
        #expect(recorded.accountId == peerAccountId)

        guard case .sendFailed = recorded.failure else {
            Issue.record("Expected sendFailed, got \(String(describing: recorded.failure))")
            return
        }

        #expect(pairedHosts.checkpoints.snapshot.isEmpty)
        #expect(await !dataChannel.didClose)
    }
}
