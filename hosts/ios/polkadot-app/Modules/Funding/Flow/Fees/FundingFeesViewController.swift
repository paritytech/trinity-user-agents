import UIKit

final class FundingFeesViewController: FundingScreenController<FundingFeesView> {
    private let presenter: FundingFeesPresenterProtocol
    private lazy var actions = FundingFeesView.Actions(
        back: presenter.back
    )

    init(presenter: FundingFeesPresenterProtocol) {
        self.presenter = presenter
        super.init(
            screen: .fees,
            title: String(localized: .Funding.feesTitle),
            onLoad: presenter.setup,
            onBack: presenter.back
        )
    }

    @available(*, unavailable)
    @MainActor dynamic required init?(coder _: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }
}

extension FundingFeesViewController: FundingFeesViewProtocol {
    func didReceive(viewModel: FundingFeesViewModel) {
        rootView = FundingFeesView(viewModel: viewModel, actions: actions)
    }
}
