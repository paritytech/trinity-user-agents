import PolkadotUI
import TrUAPIHost
import UIKitExt

protocol PolkadotSignInViewProtocol: ControllerBackedProtocol {
    func didReceive(viewModel: PolkadotSignInViewLayout.ViewModel)
}

@MainActor
protocol PolkadotSignInPresenterProtocol: AnyObject {
    func setup()
    func approve()
    func cancel()
}

protocol PolkadotSignInInteractorInputProtocol: AnyObject, Sendable {
    func setup()
    func answer(approved: Bool)
}

@MainActor
protocol PolkadotSignInInteractorOutputProtocol: AnyObject {
    func didReceiveReview(_ review: PairHostReview)
    func didFinishPairing(with outcome: PairHostOutcome)
    func didFailToPair(with error: Error)
}

enum PolkadotSignInResult {
    case success(PairedHost)
    case noFreeSlots(message: String)
    case failed
}

@MainActor
protocol PolkadotSignInWireframeProtocol: AuthorizationPresentable {
    func hide(view: PolkadotSignInViewProtocol?, with result: PolkadotSignInResult?)
}
