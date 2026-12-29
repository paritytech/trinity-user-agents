import os
import TrUAPIHost

/// The pairing the user has started, so that the core's prompt reaches the
/// sheet that started it.
final class PendingHostPairing: Sendable {
    struct AnotherPairingRuns: Error {}

    private let confirmer = OSAllocatedUnfairLock<(any PairHostConfirming)?>(initialState: nil)

    func during<Outcome>(
        _ confirmer: any PairHostConfirming,
        _ pair: () async throws -> Outcome
    ) async throws -> Outcome {
        let started = self.confirmer.withLock { current in
            guard current == nil else { return false }
            current = confirmer
            return true
        }
        guard started else { throw AnotherPairingRuns() }
        defer { self.confirmer.withLock { $0 = nil } }

        return try await pair()
    }

    /// Declines a prompt no sheet waits for.
    func confirm(_ review: PairHostReview) async -> Bool {
        guard let confirmer = confirmer.withLock({ $0 }) else { return false }

        return await confirmer.confirmPairing(with: review)
    }
}
