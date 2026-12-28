import Testing
import TrUAPIHost

@testable import polkadot_app

@MainActor
struct PolkadotSignInPresenterTests {
    private let wireframe = MockPolkadotSignInWireframe()

    @Test func refusedStackTellsWhichStackToOpen() throws {
        let refusal = PairingStackRefusal.otherStack(name: "Polkadot", link: "polkadotapp://stack?key=0x01")

        makePresenter().didFailToFetchInput(with: PairingError.StackRefused(refusal: refusal))

        guard case let .otherStack(name, link) = try #require(wireframe.results.first) else {
            Issue.record("Expected otherStack, got \(wireframe.results)")
            return
        }
        #expect(name == "Polkadot")
        #expect(link == "polkadotapp://stack?key=0x01")
    }

    @Test func anyOtherErrorIsAFailedSignIn() throws {
        makePresenter().didFailToFetchInput(with: PairingError.StackRefused(refusal: .noLink))

        guard case .failed = try #require(wireframe.results.first) else {
            Issue.record("Expected failed, got \(wireframe.results)")
            return
        }
    }
}

private extension PolkadotSignInPresenterTests {
    func makePresenter() -> PolkadotSignInPresenter {
        PolkadotSignInPresenter(interactor: MockPolkadotSignInInteractor(), wireframe: wireframe)
    }
}
