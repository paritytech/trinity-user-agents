import UIKit

@MainActor
enum AppUpdatePromptPresenterFactory {
    static func createPresenter(in windowScene: UIWindowScene) -> AppUpdatePromptPresenter? {
        guard let installedBuild = Bundle.main.appBuild.flatMap(UInt64.init) else { return nil }

        let interactor = AppUpdatePromptInteractor(
            configObserver: FirebaseFacade.shared,
            installedBuild: installedBuild
        )
        let wireframe = AppUpdatePromptWireframe(windowScene: windowScene, application: .shared)
        let presenter = AppUpdatePromptPresenter(wireframe: wireframe, interactor: interactor)

        interactor.presenter = presenter

        return presenter
    }
}
