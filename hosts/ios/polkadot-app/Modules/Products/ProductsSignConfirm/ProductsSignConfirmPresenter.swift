import Foundation
import PolkadotUI

/// Drives `PolkadotSigningViewController` for core signing confirmations: the sign action approves the request instead
/// of signing.
@MainActor
final class ProductsSignConfirmPresenter {
    weak var view: PolkadotSigningViewProtocol?

    private let interactor: ProductsSignConfirmInteractorInputProtocol
    private let wireframe: ProductsSignConfirmWireframeProtocol
    private let imageLoader: CIDImageLoader?

    private var model: ProductsSignConfirmModel?
    private var isInProgress = false
    private var failureMessage: String?

    init(
        interactor: ProductsSignConfirmInteractorInputProtocol,
        wireframe: ProductsSignConfirmWireframeProtocol,
        imageLoader: CIDImageLoader?
    ) {
        self.interactor = interactor
        self.wireframe = wireframe
        self.imageLoader = imageLoader
    }
}

extension ProductsSignConfirmPresenter: PolkadotSigningPresenterProtocol {
    func setup() {
        interactor.setup()
        provideViewModel()
    }

    func sign() {
        guard model != nil else {
            return
        }
        wireframe.hide(view: view, decision: true)
    }

    func cancel() {
        wireframe.hide(view: view, decision: false)
    }

    func viewDetails() {
        guard let model else {
            return
        }
        wireframe.showViewDetails(
            with: model.detailsText,
            isTransaction: model.isTransaction,
            view: view
        )
    }
}

extension ProductsSignConfirmPresenter: ProductsSignConfirmInteractorOutputProtocol {
    func didStartParsingRequest() {
        isInProgress = true
        provideViewModel()
    }

    func didFinishParsingRequest(with model: ProductsSignConfirmModel) {
        self.model = model
        isInProgress = false
        provideViewModel()
    }

    func didFailToParseRequest(with error: Error) {
        isInProgress = false
        failureMessage = failureText(for: error)
        provideViewModel()
    }
}

private extension ProductsSignConfirmPresenter {
    func provideViewModel() {
        if let failureMessage {
            view?.didReceive(viewModel: .failure(failureMessage))
        } else if isInProgress {
            view?.didReceive(viewModel: .inProgress)
        } else if let model {
            view?.didReceive(viewModel: .result(.init(
                hostName: model.requester.name,
                iconViewModel: requesterIconViewModel(for: model.requester),
                transactionDescription: model.descriptionText,
                signingAccount: model.signingAccountText
            )))
        }
    }

    func requesterIconViewModel(for requester: PolkadotSigningRequester) -> ImageViewModelProtocol? {
        guard let icon = requester.icon, let imageLoader else { return nil }
        return CIDImageViewModel(reference: icon, imageLoader: imageLoader)
    }

    /// A localized failure title plus the specific mapping error, so a failed
    /// review shows what went wrong rather than a generic message.
    func failureText(for error: Error) -> String {
        let detail = (error as? LocalizedError)?.errorDescription ?? String(describing: error)
        return String(localized: .polkadotSigningFailure) + "\n" + detail
    }
}
