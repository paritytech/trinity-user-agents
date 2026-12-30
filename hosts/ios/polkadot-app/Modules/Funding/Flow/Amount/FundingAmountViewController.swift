import PolkadotUI
import UIKit

final class FundingAmountViewController: FundingScreenController<FundingAmountView> {
    private let presenter: FundingAmountPresenterProtocol
    private lazy var actions = FundingAmountView.Actions(
        selectRail: presenter.selectRail,
        changeAmount: presenter.amountTextChanged,
        proceed: presenter.continueFromAmount
    )
    private var history: FundingHistoryClock = .hidden {
        didSet {
            guard history != oldValue else { return }
            onTopBarItemChanged?()
        }
    }

    override var topBarButtons: [TopBarItem.Button] {
        guard history != .hidden else { return [] }

        return [
            .fundingHistory(
                isRunning: history == .running,
                action: { [weak presenter] in presenter?.showHistory() }
            )
        ]
    }

    init(presenter: FundingAmountPresenterProtocol) {
        self.presenter = presenter
        super.init(screen: .amount, onLoad: presenter.setup)
    }

    @available(*, unavailable)
    @MainActor dynamic required init?(coder _: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }
}

extension FundingAmountViewController: FundingAmountViewProtocol {
    func didReceive(viewModel: FundingAmountViewModel) {
        rootView = FundingAmountView(viewModel: viewModel, actions: actions)
        topBarTitle = viewModel.title
        history = viewModel.history
    }
}
