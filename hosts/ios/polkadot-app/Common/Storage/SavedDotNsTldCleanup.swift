import Foundation
import IssueMonitoring
import Keystore_iOS

/// Removes the TLD that older builds read from the contracts chain and saved.
///
/// Accounts and keys derive under the TLD, so a saved TLD that differs from the stack's means
/// this install's accounts moved to other keys. The app cannot show that otherwise, so it is
/// reported as an issue, which names the build it happened in. Release links no issue reporter,
/// so there the key is only removed. Runs on every launch: a second run finds nothing to remove.
enum SavedDotNsTldCleanup {
    static let key = "dotNsTld"

    static func run(
        stackTld: String = TrUAPIBundledStack.tld,
        settingsManager: SettingsManagerProtocol = SettingsManager.shared,
        issueReporter: IssueReporting = IssueReportingFacade.shared
    ) {
        guard let savedTld = settingsManager.string(for: key) else {
            return
        }

        if savedTld != stackTld {
            issueReporter.report(CriticalIssue(flow: "dotns-tld", kind: "saved-tld-differs"))
        }

        settingsManager.removeValue(for: key)
    }
}
