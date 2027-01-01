import UIKit

final class FundingTokenViewController: FundingScreenController<FundingTokenView> {
    private let presenter: FundingTokenPresenterProtocol
    private lazy var actions = FundingTokenView.Actions(
        chooseToken: presenter.chooseToken
    )

    init(presenter: FundingTokenPresenterProtocol) {
        self.presenter = presenter
        super.init(
            screen: .token,
            title: String(localized: .Funding.tokenTitle),
            onLoad: presenter.setup,
            onBack: presenter.back
        )
    }

    @available(*, unavailable)
    @MainActor dynamic required init?(coder _: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }
}

extension FundingTokenViewController: FundingTokenViewProtocol {
    func didReceive(viewModel: FundingTokenViewModel) {
        rootView = FundingTokenView(viewModel: viewModel, actions: actions)
    }
}
