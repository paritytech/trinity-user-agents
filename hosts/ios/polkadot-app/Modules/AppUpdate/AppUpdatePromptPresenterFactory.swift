import UIKit

@MainActor
enum AppUpdatePromptPresenterFactory {
    static func createPresenter(in windowScene: UIWindowScene) -> AppUpdatePromptPresenter? {
        #if DEBUG || E2E_TEST
            // These builds carry the project's build number rather than a nightly's, so the prompt would cover
            // every launch of a development or UI automation build.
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
