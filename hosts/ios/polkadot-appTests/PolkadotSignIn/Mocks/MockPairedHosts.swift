@testable import polkadot_app
import Foundation
import os
import TrUAPIHost

final class MockPairedHosts: PairedHostsProviding {
    enum CheckpointCall: Equatable, Sendable {
        case read(PairingId)
        case advance(PairingId, UInt64)
        case offer(PairingId, String)
    }

    let checkpoints = DeviceSyncTestEventRecorder<CheckpointCall>()
    private let checkpoint: OSAllocatedUnfairLock<Result<DeviceSyncCheckpoint, DeviceSyncError>>
    private let currentHosts: OSAllocatedUnfairLock<[PairedHost]>
    private let stream: AsyncStream<[PairedHost]>
    private let continuation: AsyncStream<[PairedHost]>.Continuation

    init(
        hosts: [PairedHost] = [],
        checkpoint: Result<DeviceSyncCheckpoint, DeviceSyncError> = .success(
            .init(outgoingUpdateTime: nil, lastSyncOfferId: nil)
        )
    ) {
        self.checkpoint = OSAllocatedUnfairLock(initialState: checkpoint)
        currentHosts = OSAllocatedUnfairLock(initialState: hosts)
        (stream, continuation) = AsyncStream.makeStream()
    }

    func hosts() async throws -> [PairedHost] {
        currentHosts.withLock { $0 }
    }

    func observeHosts() -> AsyncStream<[PairedHost]> {
        stream
    }

    func send(_ hosts: [PairedHost]) {
        currentHosts.withLock { $0 = hosts }
        continuation.yield(hosts)
    }

    func pair(deeplink _: String, confirmer _: any PairHostConfirming) async throws -> PairHostOutcome {
        .declined
    }

    func unpair(peer _: PairedSsoPeer) async throws {}

    func restoreCheckpoint(_ value: DeviceSyncCheckpoint) {
        checkpoint.withLock { $0 = .success(value) }
    }

    func deviceSyncCheckpoint(id: PairingId) async throws -> DeviceSyncCheckpoint {
        try record(.read(id))
    }

    func advanceDeviceSyncCheckpoint(id: PairingId, throughMs: UInt64) async throws {
        try record(.advance(id, throughMs))
    }

    func saveDeviceSyncOffer(id: PairingId, offerId: String) async throws {
        try record(.offer(id, offerId))
    }

    @discardableResult
    private func record(_ call: CheckpointCall) throws -> DeviceSyncCheckpoint {
        checkpoints.record(call)
        return try checkpoint.withLock { try $0.get() }
    }
}

extension PairedHost {
    static func desktop(accountId: Data, pairingId: PairingId = 1) -> PairedHost {
        PairedHost(
            pairingId: pairingId,
            peer: PairedSsoPeer(
                statementAccountId: accountId,
                encryptionPublicKey: Data(repeating: 4, count: 32)
            ),
            metadata: PairingProposalMetadata(
                hostName: "Polkadot Desktop",
                hostVersion: nil,
                platformType: nil,
                platformVersion: nil,
                stack: nil
            ),
            pairedAt: 0
        )
    }
}
