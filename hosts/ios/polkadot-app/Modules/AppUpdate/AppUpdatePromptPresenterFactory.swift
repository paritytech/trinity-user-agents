import UIKit

@MainActor
enum AppUpdatePromptPresenterFactory {
    static func createPresenter(in windowScene: UIWindowScene) -> AppUpdatePromptPresenter? {
        #if E2E_TEST
            // A simulator cannot install the build the prompt links to, so the prompt would only cover the
            // screens UI automation drives.
            return nil
        #else
            guard let installedBuild = Bundle.main.appBuild.flatMap(UInt64.init) else { return nil }

            let interactor = AppUpdatePromptInteractor(
                configObserver: FirebaseFacade.shared,
                installedBuild: installedBuild
            )
            let wireframe = AppUpdatePromptWireframe(windowScene: windowScene, application: .shared)
            let presenter = AppUpdatePromptPresenter(wireframe: wireframe, interactor: interactor)

            interactor.presenter = presenter

            return presenter
        #endif
    }
}
