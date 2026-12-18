import DesignSystem
import PolkadotUI
import UIKitExt

@MainActor
protocol MinimalOnboardingViewProtocol: ControllerBackedProtocol {
    func didReceive(state: MinimalOnboardingViewModel.State)
}

@MainActor
protocol MinimalOnboardingPresenterProtocol: AnyObject {
    func setup()
    func change(name: String)
    func change(digits: Int)
    func change(theme: ThemeSelection)
    func reroll()
    func proceed()
    func recover()
}

enum MinimalOnboardingNameCheck: Equatable {
    case available(digits: [Int])
    case taken
    case invalid
}

enum MinimalOnboardingAccountOutcome: Equatable {
    case created
    /// Root makes or restores the account on its own screens, as it would have without this one.
    case existing
}

protocol MinimalOnboardingInteractorInputProtocol: AnyObject {
    func canRecoverAccount() -> Bool
    /// The theme manager redraws the app, so it is told on the main actor.
    @MainActor func apply(theme: ThemeSelection)
    func check(name: String) async throws -> MinimalOnboardingNameCheck
    func createAccount(for username: Username) async throws -> MinimalOnboardingAccountOutcome
}

/// The username claim the interactor runs reports here too: it asks for the passcode before it makes the wallet.
@MainActor
protocol MinimalOnboardingInteractorOutputProtocol: ClaimLiteUsernameInteractorOutputProtocol {}

@MainActor
protocol MinimalOnboardingWireframeProtocol: AuthorizationPresentable {
    func showRecovery(from view: ControllerBackedProtocol?)
    func finishWithNewAccount()
    func continueWithExistingAccount(prefilling username: Username)
}
