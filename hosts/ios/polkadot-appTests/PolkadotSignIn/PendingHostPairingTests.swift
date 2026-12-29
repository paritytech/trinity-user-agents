import Foundation
import Testing
import TrUAPIHost
@testable import polkadot_app

@Suite("Pending host pairing")
struct PendingHostPairingTests {
    private let pending = PendingHostPairing()
    private let host = PairedHost.desktop(accountId: Data(repeating: 2, count: 32))

    /// The core asks through one callback whichever pairing it runs, so its prompt has to reach the sheet
    /// of that pairing, and nobody once the pairing is over.
    @Test("the core's prompt is answered by the sheet of the pairing that runs, and declined without one")
    func promptReachesTheRunningPairing() async throws {
        let review = PairHostReview(peer: host.peer, metadata: host.metadata)

        let whilePairing = try await pending.during(ApprovingSheet()) { await pending.confirm(review) }
        let afterPairing = await pending.confirm(review)

        #expect([whilePairing, afterPairing] == [true, false])
    }

    @Test("a second pairing is refused while one runs, so the first sheet keeps the prompt")
    func secondPairingIsRefused() async {
        await #expect(throws: PendingHostPairing.AnotherPairingRuns.self) {
            try await pending.during(ApprovingSheet()) {
                try await pending.during(ApprovingSheet()) {}
            }
        }
    }
}

private final class ApprovingSheet: PairHostConfirming {
    func confirmPairing(with _: PairHostReview) async -> Bool {
        true
    }
}
