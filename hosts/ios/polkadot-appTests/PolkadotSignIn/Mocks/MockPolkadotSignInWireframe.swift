@testable import polkadot_app

final class MockPolkadotSignInWireframe: PolkadotSignInWireframeProtocol {
    private(set) var results: [PolkadotSignInResult?] = []

    func hide(view _: PolkadotSignInViewProtocol?, with result: PolkadotSignInResult?) {
        results.append(result)
    }
}
