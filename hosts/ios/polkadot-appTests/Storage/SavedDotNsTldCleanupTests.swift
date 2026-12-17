import Foundation
import IssueMonitoring
import Keystore_iOS
import Testing

@testable import polkadot_app

/// Accounts derive under the TLD, so a saved TLD that differs from the stack's is the one sign
/// that an update moved this install's accounts. It must reach the issues the team watches.
@Suite("Saved dotNS TLD cleanup")
struct SavedDotNsTldCleanupTests {
    private let settings = InMemorySettingsManager()
    private let reporter = RecordingIssueReporter()

    @Test("a saved TLD equal to the stack's is removed without an issue")
    func removesMatchingTld() throws {
        settings.set(string: "dot", for: SavedDotNsTldCleanup.key)

        try runCleanup()

        #expect(settings.string(for: SavedDotNsTldCleanup.key) == nil)
        #expect(reporter.reported.isEmpty)
    }

    @Test("a saved TLD that differs from the stack's is reported and removed")
    func reportsAndRemovesDifferingTld() throws {
        settings.set(string: "paseo", for: SavedDotNsTldCleanup.key)

        try runCleanup()

        #expect(settings.string(for: SavedDotNsTldCleanup.key) == nil)
        #expect(reporter.reported.map { "\($0.flow).\($0.kind)" } == ["dotns-tld.saved-tld-differs"])
    }

    /// New installs and every launch after the first cleanup have no saved TLD.
    @Test("no saved TLD reports nothing")
    func ignoresMissingSavedTld() throws {
        try runCleanup()

        #expect(reporter.reported.isEmpty)
    }
}

private extension SavedDotNsTldCleanupTests {
    func runCleanup() throws {
        try SavedDotNsTldCleanup.run(stack: TestStacks.polkadot(), settingsManager: settings, issueReporter: reporter)
    }
}
