import UIKit
import UIKitExt

@MainActor
final class MinimalOnboardingWireframe: MinimalOnboardingWireframeProtocol {
    private let observer: RootStateObserving
    /// Tells root the theme step is done only once an account is restored.
    private let recoveryObserver: RootStateObserving

    init(observer: RootStateObserving, recoveryObserver: RootStateObserving) {
        self.observer = observer
        self.recoveryObserver = recoveryObserver
    }

    func showRecovery(from view: ControllerBackedProtocol?) {
        guard let recovery = AccountRecoveryViewFactory.createView(observer: recoveryObserver) else { return }
        view?.controller.navigationController?.pushViewController(recovery.controller, animated: true)
    }

    func finishWithNewAccount() {
        observer.didClaimUsername()
    }

    func continueWithExistingAccount(prefilling username: Username) {
        MinimalOnboardingDraft.username = username
        observer.didSelectTheme()
    }
}
