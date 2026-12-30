import UIKit
import PolkadotUI
import TrUAPIHost

@MainActor
final class PolkadotSignInPresenter {
    weak var view: PolkadotSignInViewProtocol?

    let interactor: PolkadotSignInInteractorInputProtocol
    let wireframe: PolkadotSignInWireframeProtocol

    private enum State {
        case loading
        case reviewing(PairHostReview)
        case pairing
    }

    private var state: State = .loading

    init(
        interactor: PolkadotSignInInteractorInputProtocol,
        wireframe: PolkadotSignInWireframeProtocol
    ) {
        self.interactor = interactor
        self.wireframe = wireframe
    }

    deinit {
        interactor.answer(approved: false)
    }
}

extension PolkadotSignInPresenter: PolkadotSignInPresenterProtocol {
    func setup() {
        interactor.setup()
        provideViewModel()
    }

    func approve() {
        guard case .reviewing = state else {
            return
        }
        wireframe.authorize(animated: true, retriable: false) { [weak self] isAuthorized in
            guard isAuthorized, let self, case .reviewing = state else {
                return
            }
            state = .pairing
            provideViewModel()
            interactor.answer(approved: true)
        }
    }

    func cancel() {
        guard case .reviewing = state else {
            return
        }
        state = .loading
        provideViewModel()
        interactor.answer(approved: false)
    }
}

extension PolkadotSignInPresenter: PolkadotSignInInteractorOutputProtocol {
    func didReceiveReview(_ review: PairHostReview) {
        state = .reviewing(review)
        provideViewModel()
    }

    func didFinishPairing(with outcome: PairHostOutcome) {
        switch outcome {
        case let .paired(host),
             let .alreadyPaired(host):
            wireframe.hide(view: view, with: .success(host))
        case .declined:
            wireframe.hide(view: view, with: nil)
        }
    }

    func didFailToPair(with error: Error) {
        if case PairHostError.NoFreeSlot = error {
            wireframe.hide(view: view, with: .noFreeSlots(message: String(localized: .polkadotSignInNoSlots)))
            return
        }

        wireframe.hide(view: view, with: .failed)
    }
}

private extension PolkadotSignInPresenter {
    func provideViewModel() {
        switch state {
        case .loading:
            view?.didReceive(viewModel: .inProgress)
        case let .reviewing(review):
            view?.didReceive(viewModel: .result(.init(
                deviceDescription: makeDeviceDescription(from: review.metadata)
            )))
        case .pairing:
            view?.didReceive(viewModel: .sendingHandshake)
        }
    }

    func makeDeviceDescription(from metadata: PairingProposalMetadata) -> String {
        guard let platformName = metadata.platformName else {
            return metadata.displayHostName
        }

        return "\(metadata.displayHostName)\n(\(platformName))"
    }
}
