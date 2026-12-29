import Foundation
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
}

final class CorePairedHosts: @unchecked Sendable {
    private let runtimeProvider: any TrUAPIHostRuntimeProviding
    private let pendingPairing: PendingHostPairing
    private let logger: LoggerProtocol

    init(
        runtimeProvider: any TrUAPIHostRuntimeProviding,
        pendingPairing: PendingHostPairing,
        logger: LoggerProtocol = Logger.shared
    ) {
        self.runtimeProvider = runtimeProvider
        self.pendingPairing = pendingPairing
        self.logger = logger
    }
}

extension CorePairedHosts: PairedHostsProviding {
    func hosts() async throws -> [PairedHost] {
        try await runtimeProvider.sharedRuntime().pairedHosts()
    }

    /// The runtime is built on first use and can fail to build, so this waits
    /// and asks again rather than ending, which would leave the list empty for
    /// the rest of the session.
    func observeHosts() -> AsyncStream<[PairedHost]> {
        AsyncStream { continuation in
            let task = Task { [runtimeProvider, logger] in
                var attempt = 0
                while !Task.isCancelled {
                    do {
                        let runtime = try runtimeProvider.sharedRuntime()
                        let changes = runtime.pairedHostChanges()
                        try await continuation.yield(runtime.pairedHosts())
                        attempt = 0
                        for try await _ in changes {
                            try await continuation.yield(runtime.pairedHosts())
                        }
                    } catch {
                        logger.warning("[paired hosts] the list could not be followed, asking again: \(error)")
                    }

                    try? await Task.sleep(for: reopenDelay(after: attempt))
                    attempt += 1
                }
                continuation.finish()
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
}
