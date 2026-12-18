import DesignSystem
import KeyDerivation
import UIKit

enum MinimalOnboardingViewFactory {
    @MainActor
    static func createView(observer: RootStateObserving) -> UIViewController {
        let themeStorage = ThemeSelectionStorage()
        let claimer = ClaimUsernameViewFactory.createLiteInteractor(hasWallets: false)
        let interactor = MinimalOnboardingInteractor(
            dependencies: MinimalOnboardingInteractorDependencies(
                usernames: UsernameOperationFactory(tokenProvider: JWTTokenManager.shared),
                entropyManager: RootEntropyManager.shared,
                backupHelper: MnemonicBackupHelper(),
                claimer: claimer,
                installation: InstallationStatusSettler(logger: Logger.shared),
                themeManager: ThemeManager.shared,
                themeStorage: themeStorage
            ),
            logger: Logger.shared
        )
        let wireframe = MinimalOnboardingWireframe(
            observer: observer,
            recoveryObserver: ThemeSettlingObserver(root: observer, storage: themeStorage)
        )
        let settings = MinimalOnboardingSettings()
        let presenter = MinimalOnboardingPresenter(
            interactor: interactor,
            wireframe: wireframe,
            settings: settings,
            logger: Logger.shared
        )
        let view = MinimalOnboardingViewController(presenter: presenter, initialTheme: settings.initialTheme)

        presenter.view = view
        claimer?.presenter = presenter

        return AppNavigationController(rootViewController: view)
    }
}
