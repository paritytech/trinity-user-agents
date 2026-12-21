import Foundation

@MainActor
enum DebugFeatureFlagsViewFactory {
    static func createView() -> DebugFeatureFlagsViewProtocol {
        let interactor = DebugFeatureFlagsInteractor(
            coreRemoteConfig: FirebaseApplicationService.shared.coreRemoteConfig,
            installationInfo: FirebaseApplicationService.shared
        )

        let wireframe = DebugFeatureFlagsWireframe()

        let presenter = DebugFeatureFlagsPresenter(interactor: interactor, wireframe: wireframe)

        let view = DebugFeatureFlagsViewController(presenter: presenter)

        presenter.view = view
        interactor.presenter = presenter

        return view
    }
}
