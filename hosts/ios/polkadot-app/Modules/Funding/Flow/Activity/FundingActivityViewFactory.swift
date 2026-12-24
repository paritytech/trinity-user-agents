import SwiftUI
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
    private let model: FundingActivityViewModel
    private let onLoad: () -> Void

    init(mode: FundingActivityMode, presenter: FundingActivityPresenterProtocol) {
        let model = FundingActivityViewModel()
        self.model = model
        onLoad = presenter.setup
        super.init(rootView: Self.content(mode: mode, model: model, actions: Self.actions(presenter)))
    }

    @available(*, unavailable)
    @MainActor dynamic required init?(coder _: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .bgSurfaceContainer
        onLoad()
    }

    func didReceive(state: FundingActivityState) {
        model.state = state
    }
}

private extension FundingActivityViewController {
    static func actions(_ presenter: FundingActivityPresenterProtocol) -> FundingHistoryView.Actions {
        FundingHistoryView.Actions(
            open: presenter.open,
            showHistory: presenter.showHistory,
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
