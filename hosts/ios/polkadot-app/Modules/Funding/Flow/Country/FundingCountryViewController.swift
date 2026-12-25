import UIKit

final class FundingCountryViewController: FundingScreenController<FundingCountryView> {
    private let presenter: FundingCountryPresenterProtocol
    private lazy var actions = FundingCountryView.Actions(
        chooseCountry: presenter.chooseCountry
    )

    init(presenter: FundingCountryPresenterProtocol) {
        self.presenter = presenter
        super.init(
            screen: .country,
            title: String(localized: .Funding.countryTitle),
            onLoad: presenter.setup,
            onBack: presenter.back
        )
    }

    @available(*, unavailable)
    @MainActor dynamic required init?(coder _: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }
}

extension FundingCountryViewController: FundingCountryViewProtocol {
    func didReceive(viewModel: FundingCountryViewModel) {
        rootView = FundingCountryView(viewModel: viewModel, actions: actions)
    }
}
