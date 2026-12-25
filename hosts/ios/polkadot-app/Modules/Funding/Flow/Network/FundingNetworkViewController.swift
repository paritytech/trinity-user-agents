import UIKit

final class FundingNetworkViewController: FundingScreenController<FundingNetworkView> {
    private let presenter: FundingNetworkPresenterProtocol
    private lazy var actions = FundingNetworkView.Actions(
        chooseNetwork: presenter.chooseNetwork
    )

    init(presenter: FundingNetworkPresenterProtocol) {
        self.presenter = presenter
        super.init(
            screen: .network,
            title: String(localized: .Funding.networkTitle),
            onLoad: presenter.setup,
            onBack: presenter.back
        )
    }

    @available(*, unavailable)
    @MainActor dynamic required init?(coder _: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }
}

extension FundingNetworkViewController: FundingNetworkViewProtocol {
    func didReceive(viewModel: FundingNetworkViewModel) {
        rootView = FundingNetworkView(viewModel: viewModel, actions: actions)
    }
}
