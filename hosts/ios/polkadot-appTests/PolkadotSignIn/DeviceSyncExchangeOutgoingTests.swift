@testable import polkadot_app
import Foundation
import Operation_iOS
import SubstrateSdk
import Testing
import TrUAPIHost

extension DeviceSyncExchangeTests {
    // MARK: - Outgoing Updates

    @Test("Outgoing checkpoint advances only after ack")
    func outgoingCheckpointAdvancesOnlyAfterAck() async throws {
        let peerAccountId = Data(repeating: 13, count: 32)
        let pairedHosts = MockPairedHosts(hosts: [
            .desktop(accountId: Data(repeating: 14, count: 32))
        ])
        let storage = UserDataStorageTestFacade()
        let initial = Chat.DeviceSyncCheckpoint(
            identifier: peerAccountId.toHex(),
            outgoingUpdateTime: nil,
            lastSyncOfferId: "offer"
        )
        try await storage.makeRepo(mapper: DeviceSyncCheckpointMapper())
            .saveOperation({ [initial] }, { [] })
            .asyncExecute()

        let dataChannel = MockDevicePeerConnectionFlow(startResult: .success(()))

        let session = makeSession(
            peerAccountId: peerAccountId,
            flow: dataChannel,
            pairedHosts: pairedHosts,
            storageFacade: storage
        )

        let startedAt = Date().toChatTimestamp()
        await session.start()
        await dataChannel.sendState(.connected)
        let sentUpdate = await dataChannel.waitForSentUpdate()
        let sentAt = Date().toChatTimestamp()

        #expect(sentUpdate.timePoint >= startedAt)
        #expect(sentUpdate.timePoint <= sentAt)
        var checkpoints = storage.subscribeSnapshot(mapper: AnyCoreDataMapper(DeviceSyncCheckpointMapper()))
            .makeAsyncIterator()
        #expect(try await checkpoints.next() == [initial])

        await dataChannel.emitAck(Chat.DeviceSyncUpdateAck(id: sentUpdate.id))
        let expected = Chat.DeviceSyncCheckpoint(
            identifier: peerAccountId.toHex(),
            outgoingUpdateTime: sentUpdate.timePoint,
            lastSyncOfferId: initial.lastSyncOfferId
        )
        #expect(try await checkpoints.next() == [expected])

        await session.close()
    }

    @Test("Ack timeout retries from the durable checkpoint without closing the connection")
    func ackTimeoutRetriesWithoutClosingConnection() async throws {
        let peerAccountId = Data(repeating: 18, count: 32)
        let pairedHosts = MockPairedHosts(hosts: [
            .desktop(accountId: Data(repeating: 19, count: 32))
        ])
        let dataChannel = MockDevicePeerConnectionFlow(startResult: .success(()))
        let failureRecorder = DeviceSyncFailureRecorder()
        let sleeper = ManualDeviceSyncSleeper()

        let session = makeSession(
            peerAccountId: peerAccountId,
            flow: dataChannel,
            failureRecorder: failureRecorder,
            pairedHosts: pairedHosts,
            ackTimeout: .seconds(30),
            sleep: { duration in try await sleeper.sleep(for: duration) }
        )

        await session.start()
        await dataChannel.sendState(.connected)
        let sentUpdate = await dataChannel.waitForSentUpdate()
        await sleeper.waitUntilSleeping()
        sleeper.advance()

        let updates = await dataChannel.waitForSentUpdateCount(2)
        #expect(updates.count >= 2)
        #expect(updates[1].timePoint >= sentUpdate.timePoint)
        #expect(await failureRecorder.recordedFailure == nil)
        #expect(await !dataChannel.didClose)
        await session.close()
    }

    @Test("Ack timeout during a blocked multi-chunk push retries without advancing its checkpoint")
    func ackTimeoutDuringBlockedPushPreservesSnapshotAccounting() async throws {
        let peerAccountId = Data(repeating: 31, count: 32)
        let hosts = (1 ... 3).map { index in
            PairedHost.desktop(accountId: Data(repeating: UInt8(index), count: 32))
        }
        let pairedHosts = MockPairedHosts(hosts: hosts)

        let dataChannel = MockDevicePeerConnectionFlow(
            startResult: .success(()),
            suspendUpdateAtIndex: 1
        )
        let storage = UserDataStorageTestFacade()
        let sleeper = ManualDeviceSyncSleeper()
        let session = makeSession(
            peerAccountId: peerAccountId,
            flow: dataChannel,
            pairedHosts: pairedHosts,
            storageFacade: storage,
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
        await Task.yield()

        await dataChannel.resumeBlockedSend()
        let updates = await dataChannel.waitForSentUpdateCount(6)
        #expect(updates.count == 6)
        var checkpoints = storage.subscribeSnapshot(mapper: AnyCoreDataMapper(DeviceSyncCheckpointMapper()))
            .makeAsyncIterator()
        #expect(try await checkpoints.next() == [])

        for update in updates.suffix(3) {
            await dataChannel.emitAck(Chat.DeviceSyncUpdateAck(id: update.id))
        }

        #expect(try await checkpoints.next()?.first?.outgoingUpdateTime == updates.last?.timePoint)
        await session.close()
    }

    @Test("Send update failure notifies failure handler")
    func sendUpdateFailureNotifiesFailureHandler() async throws {
        let peerAccountId = Data(repeating: 21, count: 32)
        let pairedHosts = MockPairedHosts(hosts: [
            .desktop(accountId: Data(repeating: 22, count: 32))
        ])
        let storage = UserDataStorageTestFacade()
        let dataChannel = MockDevicePeerConnectionFlow(
            startResult: .success(()),
            sendUpdateResult: .failure(MockDeviceSyncError.sendUpdateFailed)
        )
        let failureRecorder = DeviceSyncFailureRecorder()

        let session = makeSession(
            peerAccountId: peerAccountId,
            flow: dataChannel,
            failureRecorder: failureRecorder,
            pairedHosts: pairedHosts,
            storageFacade: storage
        )

        await session.start()
        await dataChannel.sendState(.connected)

        let recorded = await failureRecorder.waitForRecordedFailure()
        #expect(recorded.accountId == peerAccountId)

        guard case .sendFailed = recorded.failure else {
            Issue.record("Expected sendFailed, got \(String(describing: recorded.failure))")
            return
        }

        let checkpoints = storage.makeRepo(mapper: DeviceSyncCheckpointMapper())
        #expect(try await checkpoints.fetchCountOperation().asyncExecute() == 0)
        #expect(await !dataChannel.didClose)
    }
}
