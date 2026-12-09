import Foundation
import Testing
import Keystore_iOS

@testable import polkadot_app

/// Accounts derive under the TLD, so a saved TLD that differs from the stack's is the one sign
/// that an update moved this install's accounts. It must reach the log that leaves the device.
@Suite("Saved dotNS TLD cleanup")
struct SavedDotNsTldCleanupTests {
    @Test("a saved TLD equal to the stack's is removed without a log line")
    func removesMatchingTld() {
        let settings = InMemorySettingsManager()
        settings.set(string: "dot", for: "dotNsTld")
        let logger = RecordingLogger()

        SavedDotNsTldCleanup(settingsManager: settings, logger: logger).run(stackTld: "dot")

        #expect(settings.string(for: "dotNsTld") == nil)
        #expect(logger.lines.isEmpty)
    }

    @Test("a saved TLD that differs from the stack's is logged and removed")
    func logsAndRemovesDifferingTld() {
        let settings = InMemorySettingsManager()
        settings.set(string: "paseo", for: "dotNsTld")
        let logger = RecordingLogger()

        SavedDotNsTldCleanup(settingsManager: settings, logger: logger).run(stackTld: "dot")

        #expect(settings.string(for: "dotNsTld") == nil)
        #expect(logger.lines == [
            .warning("[truapi.stack] The saved dotNS TLD paseo differs from the stack's TLD dot")
        ])
    }
}
