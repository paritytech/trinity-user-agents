import Foundation
import Keystore_iOS

/// Removes the TLD that older builds read from the contracts chain and saved.
///
/// Accounts and keys derive under the TLD, so a saved TLD that differs from the stack's means
/// this install's accounts moved to other keys. The app cannot show that otherwise, so it is
/// logged where it leaves the device.
struct SavedDotNsTldCleanup {
    private static let key = "dotNsTld"

    private let settingsManager: SettingsManagerProtocol
    private let logger: LoggerProtocol

    init(
        settingsManager: SettingsManagerProtocol = SettingsManager.shared,
        logger: LoggerProtocol = Logger.shared
    ) {
        self.settingsManager = settingsManager
        self.logger = logger
    }

    func run(stackTld: String) {
        guard let savedTld = settingsManager.string(for: Self.key) else { return }

        if savedTld != stackTld {
            logger.warning("[truapi.stack] The saved dotNS TLD \(savedTld) differs from the stack's TLD \(stackTld)")
        }

        settingsManager.removeValue(for: Self.key)
    }
}
