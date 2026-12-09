import Foundation
import Keystore_iOS
import Products

/// Removes the TLD that older builds read from the contracts chain and saved.
///
/// Accounts and keys derive under the TLD, so a saved TLD that differs from the stack's means
/// this install's accounts moved to other keys. The app cannot show that otherwise, so it is
/// logged where it leaves the device. Runs on every launch: a second run finds nothing to remove.
enum SavedDotNsTldCleanup {
    static let key = "dotNsTld"

    static func run(
        tldProvider: DotNsTldProviding = DotNsTldProviderFacade.shared,
        settingsManager: SettingsManagerProtocol = SettingsManager.shared,
        logger: LoggerProtocol = Logger.shared
    ) {
        guard
            let savedTld = settingsManager.string(for: key),
            let stackTld = tldProvider.currentTld()
        else {
            return
        }

        if savedTld != stackTld {
            logger.warning("[truapi.stack] The saved dotNS TLD \(savedTld) differs from the stack's TLD \(stackTld)")
        }

        settingsManager.removeValue(for: key)
    }
}
