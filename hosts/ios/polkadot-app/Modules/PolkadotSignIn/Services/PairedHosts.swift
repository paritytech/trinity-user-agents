import Foundation
import StructuredConcurrency
import TrUAPIHost

/// Answers the core when it asks whether to pair with the host a pairing code names.
protocol PairHostConfirming: AnyObject, Sendable {
    func confirmPairing(with review: PairHostReview) async -> Bool
}

/// The hosts paired with the wallet. The core keeps them, answers their pairing
/// codes, serves their requests and unpairs them.
protocol PairedHostsProviding: Sendable {
    /// The paired hosts, oldest first.
    func hosts() async throws -> [PairedHost]

    /// The paired hosts now and after every change, oldest first.
    func observeHosts() -> AsyncStream<[PairedHost]>

    /// Pairs with the host that shows the code in `deeplink`, once `confirmer`
    /// approves it. Throws `PairHostError`.
    func pair(deeplink: String, confirmer: any PairHostConfirming) async throws -> PairHostOutcome

    /// Throws `UnpairHostError`.
    func unpair(peer: PairedSsoPeer) async throws

    func deviceSyncCheckpoint(id: PairingId) async throws -> DeviceSyncCheckpoint
    func advanceDeviceSyncCheckpoint(id: PairingId, throughMs: UInt64) async throws
    func saveDeviceSyncOffer(id: PairingId, offerId: String) async throws
}

final class CorePairedHosts {
    private let runtimeProvider: any TrUAPIHostRuntimeProviding
    private let pendingPairing: PendingHostPairing
    private let retry: PairedHostsRetry

    init(
        runtimeProvider: any TrUAPIHostRuntimeProviding,
        pendingPairing: PendingHostPairing,
        retry: PairedHostsRetry = .init()
    ) {
        self.runtimeProvider = runtimeProvider
        self.pendingPairing = pendingPairing
        self.retry = retry
    }
}

extension CorePairedHosts: PairedHostsProviding {
    func hosts() async throws -> [PairedHost] {
        try await runtimeProvider.sharedRuntime().pairedHosts()
    }

    func observeHosts() -> AsyncStream<[PairedHost]> {
        AsyncStream { continuation in
            let task = Task { [runtimeProvider, retry] in
                defer { continuation.finish() }
                try? await withRetry(strategy: retry) {
                    let runtime = try runtimeProvider.sharedRuntime()
                    try Task.checkCancellation()
                    let changes = runtime.pairedHostChanges()
                    try await continuation.yield(runtime.pairedHosts())
                    for try await _ in changes {
                        try await continuation.yield(runtime.pairedHosts())
                    }
                }
            }
            continuation.onTermination = { _ in task.cancel() }
        }
    }

    func pair(deeplink: String, confirmer: any PairHostConfirming) async throws -> PairHostOutcome {
        try await pendingPairing.during(confirmer) {
            try await runtimeProvider.sharedRuntime().pairHost(deeplink: deeplink)
        }
    }

    func unpair(peer: PairedSsoPeer) async throws {
        try await runtimeProvider.sharedRuntime().unpairHost(peer: peer)
    }

    func deviceSyncCheckpoint(id: PairingId) async throws -> DeviceSyncCheckpoint {
        try await runtimeProvider.sharedRuntime().deviceSyncCheckpoint(id: id)
    }

    func advanceDeviceSyncCheckpoint(id: PairingId, throughMs: UInt64) async throws {
        try await runtimeProvider.sharedRuntime().advanceDeviceSyncCheckpoint(id: id, throughMs: throughMs)
    }

    func saveDeviceSyncOffer(id: PairingId, offerId: String) async throws {
        try await runtimeProvider.sharedRuntime().saveDeviceSyncOffer(id: id, offerId: offerId)
    }
}

struct PairedHostsRetry: RetryStrategy {
    private let logger: LoggerProtocol
    private let clock: any Clock<Duration>
    private var attempt = 0

    init(logger: LoggerProtocol = Logger.shared, clock: any Clock<Duration> = ContinuousClock()) {
        self.logger = logger
        self.clock = clock
    }

    mutating func decideOnFailure(_ error: Error) async throws {
        logger.warning("[paired hosts] reopening stream: \(error)")
        try await clock.sleep(for: reopenDelay(after: attempt))
        attempt += 1
    }
}
