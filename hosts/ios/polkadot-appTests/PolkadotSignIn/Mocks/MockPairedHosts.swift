@testable import polkadot_app
import Foundation
import os
import TrUAPIHost

final class MockPairedHosts: PairedHostsProviding {
    private let currentHosts: OSAllocatedUnfairLock<[PairedHost]>
    private let stream: AsyncStream<[PairedHost]>
    private let continuation: AsyncStream<[PairedHost]>.Continuation

    init(hosts: [PairedHost] = []) {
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
}

extension PairedHost {
    static func desktop(accountId: Data, pairedAt: UInt64 = 0) -> PairedHost {
        PairedHost(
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
            pairedAt: pairedAt
        )
    }
}
