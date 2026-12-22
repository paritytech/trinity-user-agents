import Foundation
import Products

enum BrowseViewFactory {
    @MainActor
    static func createView(
        flowStateProvider: any SPAFlowStateProviding
    ) -> BrowseViewProtocol {
        let spaFlowState = flowStateProvider.flowState()

        let interactor = BrowseInteractor(hostProvider: spaFlowState.hostProvider)
        let wireframe = BrowseWireframe(flowStateProvider: flowStateProvider)
        let presenter = BrowsePresenter(interactor: interactor, wireframe: wireframe)

        let viewController = BrowseViewController(presenter: presenter)

        interactor.presenter = presenter
        presenter.view = viewController

        return viewController
    }
}
