import Foundation
import StructuredConcurrency
import Testing
import TrUAPIHost
@testable import polkadot_app

@Suite("Pending host pairing")
struct PendingHostPairingTests {
    private let pending = PendingHostPairing()

    /// The core asks through one callback whichever pairing it runs, so its prompt has to reach the sheet
    /// of that pairing, and nobody once the pairing is over.
    @Test("the core's prompt is answered by the sheet of the pairing that runs, and declined without one")
    func promptReachesTheRunningPairing() async throws {
        let host = PairedHost.desktop(accountId: Data(repeating: 2, count: 32))
        let review = PairHostReview(peer: host.peer, metadata: host.metadata)

        let whilePairing = try await pending.during(ApprovingSheet()) { await pending.confirm(review) }
        let afterPairing = await pending.confirm(review)

        #expect([whilePairing, afterPairing] == [true, false])
    }

    @Test("closing the sheet while it awaits consent declines the request", .timeLimit(.minutes(1)))
    @MainActor
    func closingSheetDeclinesReview() async throws {
        let permission = NetworkPermission()
        let interactor = try PolkadotSignInInteractor(
            pairedHosts: MockPairedHosts(),
            localNetworkPermissionService: permission,
            url: #require(URL(string: "polkadotapp://pair"))
        )
        var presenter: PolkadotSignInPresenter? = PolkadotSignInPresenter(
            interactor: interactor,
            wireframe: PolkadotSignInWireframe(onResult: nil)
        )
        interactor.presenter = presenter
        let host = PairedHost.desktop(accountId: Data(repeating: 2, count: 32))
        let review = PairHostReview(peer: host.peer, metadata: host.metadata)
        let answer = Task { await interactor.confirmPairing(with: review) }
        try await permission.requested.get()

        presenter = nil
        interactor.answer(approved: true)

        #expect(await answer.value == false)
    }

    @Test("a foreground cleanup leaves the slot of an unfinished pairing alone")
    func cleanupSkipsAnUncommittedPairing() async throws {
        let cleaned = AsyncValue<Void>()

        try await pending.during(ApprovingSheet()) {
            await pending.releaseSlotsIfIdle { await cleaned.signal() }
        }
        #expect(await !cleaned.isDefined)

        await pending.releaseSlotsIfIdle { await cleaned.signal() }
        #expect(await cleaned.isDefined)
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

private struct NetworkPermission: LocalNetworkPermissionServicing {
    let requested = AsyncValue<Void>()

    func requestPermissionIfNeeded() async -> LocalNetworkPermissionRequestResult {
        await requested.signal()
        return .alreadyRequested
    }
}
