import PolkadotUI
import SwiftUI
import TrUAPIHost
import UIKit

@MainActor
enum FundingActivityViewFactory {
    static func createView(
        mode: FundingActivityMode,
        viewModelFactory: FundingViewModelFactoryProtocol,
        service: FundingServiceProtocol,
        router: FundingFlowRouting
    ) -> UIViewController {
        let interactor = FundingActivityInteractor(service: service)
        let wireframe = FundingActivityWireframe(router: router)
        let presenter = FundingActivityPresenter(
            mode: mode,
            interactor: interactor,
            wireframe: wireframe,
            viewModelFactory: viewModelFactory
        )
        interactor.presenter = presenter

        let view = FundingActivityViewController(mode: mode, presenter: presenter)
        presenter.view = view
        let sheet = AppNavigationController.pageSheet(root: view, background: .bgSurfaceContainer)
        wireframe.sheet = sheet
        return sheet
    }
}

/// A session list, on a sheet like a funding flow's.
final class FundingActivityViewController: UIHostingController<AnyView>, FundingActivityViewProtocol {
    var onTopBarItemChanged: (() -> Void)?

    private let mode: FundingActivityMode
    private let presenter: FundingActivityPresenterProtocol
    private let model: FundingActivityViewModel

    init(mode: FundingActivityMode, presenter: FundingActivityPresenterProtocol) {
        let model = FundingActivityViewModel()
        self.mode = mode
        self.presenter = presenter
        self.model = model
        super.init(rootView: Self.content(mode: mode, model: model, actions: Self.actions(presenter)))
    }

    @available(*, unavailable)
    @MainActor dynamic required init?(coder _: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .bgSurfaceContainer
        presenter.setup()
    }

    func didReceive(state: FundingActivityState) {
        model.state = state
    }
}

extension FundingActivityViewController: TopBarItemProviding {
    var topBarItem: TopBarItem {
        switch mode {
        case .history:
            TopBarItem(title: String(localized: .Funding.historyTitle), back: topBarBack)
        case let .pending(direction):
            TopBarItem(
                title: pendingTitle(for: direction),
                back: topBarBack,
                buttons: [.fundingHistory { [weak self] in self?.presenter.showHistory() }]
            )
        }
    }
}

private extension FundingActivityViewController {
    func pendingTitle(for direction: FundingDirection) -> String {
        direction == .in ? String(localized: .Funding.activityToppingUp) : String(localized: .transferStatusSending)
    }

    static func actions(_ presenter: FundingActivityPresenterProtocol) -> FundingHistoryView.Actions {
        FundingHistoryView.Actions(
            open: presenter.open,
            startNew: presenter.startNew
        )
    }

    static func content(mode: FundingActivityMode, model: FundingActivityViewModel, actions: FundingHistoryView.Actions)
        -> AnyView {
        switch mode {
        case .history:
            AnyView(FundingHistoryView(model: model, actions: actions).fundingScreen())
        case let .pending(direction):
            AnyView(FundingPendingView(direction: direction, model: model, actions: actions).fundingScreen())
        }
    }
}
