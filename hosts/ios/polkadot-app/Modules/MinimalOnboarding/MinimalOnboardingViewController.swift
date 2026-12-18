import DesignSystem
import PolkadotUI
import SwiftUI
import UIKit

final class MinimalOnboardingViewController: UIHostingController<MinimalOnboardingViewLayout>, NavigationBarHiding {
    let presenter: MinimalOnboardingPresenterProtocol

    var hidesNavigationBar: Bool { true }

    init(presenter: MinimalOnboardingPresenterProtocol, initialTheme: ThemeSelection) {
        self.presenter = presenter
        let viewModel = MinimalOnboardingViewModel(initialTheme: initialTheme)
        super.init(rootView: MinimalOnboardingViewLayout(viewModel: viewModel))
    }

    @available(*, unavailable)
    required init?(coder _: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .clear

        let viewModel = rootView.viewModel
        viewModel.onNameChange = { [weak self] in self?.presenter.change(name: $0) }
        viewModel.onDigitsChange = { [weak self] in self?.presenter.change(digits: $0) }
        viewModel.onThemeChange = { [weak self] in self?.presenter.change(theme: $0) }
        viewModel.onReroll = { [weak self] in self?.presenter.reroll() }
        viewModel.onContinue = { [weak self] in self?.presenter.proceed() }
        viewModel.onRecover = { [weak self] in self?.presenter.recover() }

        presenter.setup()
    }
}

extension MinimalOnboardingViewController: MinimalOnboardingViewProtocol {
    func didReceive(state: MinimalOnboardingViewModel.State) {
        rootView.viewModel.apply(state)
    }
}
