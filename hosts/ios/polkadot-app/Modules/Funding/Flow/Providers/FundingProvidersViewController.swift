import UIKit

final class FundingProvidersViewController: FundingScreenController<FundingProviderListView> {
    private let presenter: FundingProvidersPresenterProtocol
    private lazy var actions = FundingProviderListView.Actions(
        chooseProvider: presenter.chooseProvider
    )

    init(presenter: FundingProvidersPresenterProtocol) {
        self.presenter = presenter
        super.init(
            screen: .providers,
            title: String(localized: .Funding.providersTitle),
            onLoad: presenter.setup,
            onBack: presenter.back
        )
    }

    @available(*, unavailable)
    @MainActor dynamic required init?(coder _: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }
}

extension FundingProvidersViewController: FundingProvidersViewProtocol {
    func didReceive(viewModel: FundingProvidersViewModel) {
        rootView = FundingProviderListView(viewModel: viewModel, actions: actions)
    }
}
