import UIKit

final class FundingDepositViewController: FundingScreenController<FundingDepositView> {
    private let presenter: FundingDepositPresenterProtocol

    init(presenter: FundingDepositPresenterProtocol) {
        self.presenter = presenter
        super.init(screen: .deposit, onLoad: presenter.setup)
    }

    @available(*, unavailable)
    @MainActor dynamic required init?(coder _: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }
}

extension FundingDepositViewController: FundingDepositViewProtocol {
    func didReceive(viewModel: FundingDepositViewModel, qrCode: UIImage?) {
        rootView = FundingDepositView(viewModel: viewModel, qrCode: qrCode, actions: actions)
    }
}

private extension FundingDepositViewController {
    var actions: FundingDepositView.Actions {
        FundingDepositView.Actions(
            back: presenter.back,
            close: presenter.close,
            confirmCancel: presenter.confirmCancel,
            showProgress: presenter.showProgress,
            didCopy: presenter.didCopy
        )
    }
}
