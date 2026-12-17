import Foundation
import IssueMonitoring
import Keystore_iOS
import os
import Testing

@testable import polkadot_app

/// Accounts derive under the TLD, so a saved TLD that differs from the stack's is the one sign
/// that an update moved this install's accounts. It must reach the issues the team watches.
@Suite("Saved dotNS TLD cleanup")
struct SavedDotNsTldCleanupTests {
    private let settings = InMemorySettingsManager()
    private let reporter = RecordingIssueReporter()

    @Test("a saved TLD equal to the stack's is removed without an issue")
    func removesMatchingTld() {
        settings.set(string: "dot", for: SavedDotNsTldCleanup.key)

        runCleanup(stackTld: "dot")

        #expect(settings.string(for: SavedDotNsTldCleanup.key) == nil)
        #expect(reporter.names.isEmpty)
    }

    @Test("a saved TLD that differs from the stack's is reported and removed")
    func reportsAndRemovesDifferingTld() {
        settings.set(string: "paseo", for: SavedDotNsTldCleanup.key)

        runCleanup(stackTld: "dot")

        #expect(settings.string(for: SavedDotNsTldCleanup.key) == nil)
        #expect(reporter.names == ["dotns-tld.saved-tld-differs"])
    }

    /// New installs and every launch after the first cleanup have no saved TLD.
    @Test("no saved TLD reports nothing")
    func ignoresMissingSavedTld() {
        runCleanup(stackTld: "dot")

        #expect(reporter.names.isEmpty)
    }
}

private extension SavedDotNsTldCleanupTests {
    func runCleanup(stackTld: String) {
        SavedDotNsTldCleanup.run(stackTld: stackTld, settingsManager: settings, issueReporter: reporter)
    }
}

private final class RecordingIssueReporter: IssueReporting, Sendable {
    private let issues = OSAllocatedUnfairLock(initialState: [String]())

    var names: [String] { issues.withLock { $0 } }

    func report(_ issue: CriticalIssue) {
        issues.withLock { $0.append("\(issue.flow).\(issue.kind)") }
    }
}
