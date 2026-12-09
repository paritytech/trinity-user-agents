import Foundation
import Testing
import Keystore_iOS
import Products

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

    /// New installs and every launch after the first cleanup have no saved TLD. The cleanup runs on
    /// the main thread at launch, so those launches must neither log nor open the bundled stack.
    @Test("no saved TLD logs nothing and leaves the stack unopened")
    func ignoresMissingSavedTld() {
        SavedDotNsTldCleanup.run(tldProvider: UnaskedTldProvider(), settingsManager: settings, logger: logger)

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

private struct UnaskedTldProvider: DotNsTldProviding {
    func currentTld() -> String? {
        Issue.record("The cleanup asked for the stack's TLD with no saved TLD")
        return "dot"
    }
}
