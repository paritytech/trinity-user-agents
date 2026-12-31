import StructuredConcurrency
import TrUAPIHost

/// The pairing the user has started, so that the core's prompt reaches the
/// sheet that started it.
actor PendingHostPairing {
    struct AnotherPairingRuns: Error {}

    private var confirmer: (any PairHostConfirming)?
    private var cleanup: AsyncValue<Void>?

    func during<Outcome: Sendable>(
        _ confirmer: any PairHostConfirming,
        _ pair: @Sendable () async throws -> Outcome
    ) async throws -> Outcome {
        guard self.confirmer == nil else { throw AnotherPairingRuns() }
        self.confirmer = confirmer
        defer { self.confirmer = nil }

        try await cleanup?.get()
        try Task.checkCancellation()
        return try await pair()
    }

    /// A pairing owns its slot before the core lists the host.
    func releaseSlotsIfIdle(_ release: @Sendable () async -> Void) async {
        guard confirmer == nil, cleanup == nil else { return }
        let done = AsyncValue<Void>()
        cleanup = done
        await release()
        cleanup = nil
        await done.signal()
    }

    /// Declines a prompt no sheet waits for.
    func confirm(_ review: PairHostReview) async -> Bool {
        guard let confirmer else { return false }

        return await confirmer.confirmPairing(with: review)
    }
}
