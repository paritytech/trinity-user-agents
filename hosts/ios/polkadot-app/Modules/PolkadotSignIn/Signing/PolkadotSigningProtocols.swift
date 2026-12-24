import PolkadotUI
import UIKitExt

protocol PolkadotSigningViewProtocol: ControllerBackedProtocol {
    func didReceive(viewModel: PolkadotSigningViewLayout.ViewModel)
}

@MainActor
protocol PolkadotSigningPresenterProtocol: AnyObject {
    func setup()
    func sign()
    func cancel()
    func viewDetails()
}

/// View-details navigation plus alert/error surfaces for the signing review.
@MainActor
protocol PolkadotSigningDetailsPresentable: AlertPresentable, ErrorPresentable {
    func showViewDetails(
        with text: String,
        isTransaction: Bool,
        view: PolkadotSigningViewProtocol?
    )
}

extension PolkadotSigningDetailsPresentable {
    func showViewDetails(
        with text: String,
        isTransaction: Bool,
        view: PolkadotSigningViewProtocol?
    ) {
        guard let detailsView = PolkadotSigningDetailsViewFactory.createView(
            detailsText: text,
            isTransaction: isTransaction
        ) else {
            return
        }
        let nav = AppNavigationController(rootViewController: detailsView.controller)
        view?.controller.present(nav, animated: true)
    }
}
