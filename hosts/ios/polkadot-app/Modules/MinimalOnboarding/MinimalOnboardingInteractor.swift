import DesignSystem
import Foundation
import KeyDerivation
import StructuredConcurrency

struct MinimalOnboardingInteractorDependencies {
    let usernames: UsernameOperationFactoryProtocol
    let entropyManager: RootEntropyManaging
    let backupHelper: MnemonicBackupHelperProtocol
    /// Makes the wallet behind the passcode, then claims the name, as the claim screen does.
    let claimer: ClaimUsernameInteractorInputProtocol?
    let installation: InstallationStatusSettling
    let themeManager: ThemeManagerProtocol
    let themeStorage: ThemeSelectionStoring
}

final class MinimalOnboardingInteractor {
    private let dependencies: MinimalOnboardingInteractorDependencies
    private let logger: LoggerProtocol

    /// Decided on the first try and kept: a try after a failed claim claims again, though the wallet that try made
    /// is on the device now.
    private var startsNewAccount: Bool?

    init(dependencies: MinimalOnboardingInteractorDependencies, logger: LoggerProtocol) {
        self.dependencies = dependencies
        self.logger = logger
    }
}

extension MinimalOnboardingInteractor: MinimalOnboardingInteractorInputProtocol {
    func canRecoverAccount() -> Bool {
        !hasWallets
    }

    @MainActor
    func apply(theme: ThemeSelection) {
        dependencies.themeManager.select(.app(theme))
    }

    func check(name: String) async throws -> MinimalOnboardingNameCheck {
        switch try await dependencies.usernames.availableUsernameWrapper(for: name).asyncExecute() {
        case let .available(digits):
            .available(digits: digits)
        case .taken:
            .taken
        case .invalid:
            .invalid
        case let .error(message):
            throw CheckFailed(message: message)
        }
    }

    func createAccount(for username: Username) async throws -> MinimalOnboardingAccountOutcome {
        let startsNewAccount = startsNewAccount ?? decideNewAccount()
        self.startsNewAccount = startsNewAccount

        // without a claim to run here, root's own claim screen makes the account
        guard startsNewAccount, let claimer = dependencies.claimer else {
            dependencies.themeStorage.setSelected()
            return .existing
        }

        let claimed = try await claimer.claim(username: username)
        if claimed.value != username.value {
            logger.warning("Claimed \(claimed.value) instead of \(username.value)")
        }
        await claimer.save(username: claimed)
        await dependencies.installation.settle()
        dependencies.themeStorage.setSelected()
        return .created
    }
}

private extension MinimalOnboardingInteractor {
    struct CheckFailed: Error {
        let message: String
    }

    var hasWallets: Bool {
        (try? dependencies.entropyManager.hasRootEntropy()) ?? false
    }

    /// Only where root would have sent the person to the claim screen next: no wallet on the device and none in the
    /// cloud to restore. A keystore that cannot be read counts as a wallet, so nothing is made over it.
    func decideNewAccount() -> Bool {
        guard let hasWallets = try? dependencies.entropyManager.hasRootEntropy(), !hasWallets else {
            return false
        }
        return (try? dependencies.backupHelper.checkForBackup()) != true
    }
}
