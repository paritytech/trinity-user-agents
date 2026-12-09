import Foundation
import Testing
import Keystore_iOS

@testable import polkadot_app

/// Accounts derive under the TLD, so a saved TLD that differs from the stack's is the one sign
/// that an update moved this install's accounts. It must reach the log that leaves the device.
@Suite("Saved dotNS TLD cleanup")
struct SavedDotNsTldCleanupTests {
    private let settings = InMemorySettingsManager()
    private let logger = RecordingLogger()

    @Test("a saved TLD equal to the stack's is removed without a log line")
    func removesMatchingTld() {
        settings.set(string: "dot", for: SavedDotNsTldCleanup.key)

        runCleanup(stackTld: "dot")

        #expect(settings.string(for: SavedDotNsTldCleanup.key) == nil)
        #expect(logger.lines.isEmpty)
    }

    @Test("a saved TLD that differs from the stack's is logged and removed")
    func logsAndRemovesDifferingTld() {
        settings.set(string: "paseo", for: SavedDotNsTldCleanup.key)

        runCleanup(stackTld: "dot")

        #expect(settings.string(for: SavedDotNsTldCleanup.key) == nil)
        #expect(logger.lines == [
            .warning("[truapi.stack] The saved dotNS TLD paseo differs from the stack's TLD dot")
        ])
    }

    /// Installs that never saved a TLD are most launches, so they must not report a mismatch.
    @Test("no saved TLD logs nothing")
    func ignoresMissingSavedTld() {
        runCleanup(stackTld: "dot")

        #expect(settings.string(for: SavedDotNsTldCleanup.key) == nil)
        #expect(logger.lines.isEmpty)
    }

    /// Without the stack's TLD there is nothing to compare against, and the saved value is the only
    /// record of the TLD this install derived under.
    @Test("the saved TLD stays while the stack's TLD is unknown")
    func keepsTldWhileStackTldUnknown() {
        settings.set(string: "dot", for: SavedDotNsTldCleanup.key)

        runCleanup(stackTld: nil)

        #expect(settings.string(for: SavedDotNsTldCleanup.key) == "dot")
        #expect(logger.lines.isEmpty)
    }
}

private extension SavedDotNsTldCleanupTests {
    func runCleanup(stackTld: String?) {
        SavedDotNsTldCleanup.run(
            tldProvider: StubDotNsTldProvider(tld: stackTld),
            settingsManager: settings,
            logger: logger
        )
    }
}
