import Foundation
import Testing
import TrUAPIHost

@testable import polkadot_app

@Suite("App core flag store")
struct AppCoreFlagStoreTests {
    /// A switch flipped in the debug menu has to hold at the next launch, and a build without the menu shares
    /// the database of the build it replaced, so it must neither apply nor take an override.
    @Test("An override survives a relaunch, and a build without the debug menu ignores and refuses it")
    func overrideSurvivesRelaunchWhereAccepted() throws {
        let directory = try Result<String, Error>.success(makeCoreDatabaseDirectory())
        try AppCoreFlagStore(databaseDirectory: directory, overrides: .accepted, logger: MockLogger())
            .setFlagOverride(flag: .quickjsEnabled, enabled: true)

        let relaunched = AppCoreFlagStore(databaseDirectory: directory, overrides: .accepted, logger: MockLogger())
        let withoutDebugMenu = AppCoreFlagStore(databaseDirectory: directory, overrides: .ignored, logger: MockLogger())

        let overridden = relaunched.flags().filter { $0.overrideEnabled == true && $0.enabled }
        #expect(overridden.map(\.flag) == [.quickjsEnabled])
        #expect(withoutDebugMenu.flags().filter(\.enabled) == [])
        #expect(throws: NativeFlagOverrideError.Ignored) {
            try withoutDebugMenu.setFlagOverride(flag: .materialsEnabled, enabled: true)
        }
    }

    /// A launch whose store did not open must not guess a flag on, and the debug menu and the runtime have to
    /// fail with the reason the open gave instead of a second, vaguer one.
    @Test("A store that did not open reads every flag off and hands on the error it failed with")
    func unopenedStoreReadsOffAndHandsOnItsError() {
        let logger = MockLogger()
        let missing = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString).path
        let store = AppCoreFlagStore(databaseDirectory: .success(missing), overrides: .accepted, logger: logger)

        let runtimeError = #expect(throws: NativeCoreDatabaseError.self) { try store.openedStore() }
        let overrideError = #expect(throws: NativeCoreDatabaseError.self) {
            try store.setFlagOverride(flag: .materialsEnabled, enabled: true)
        }

        #expect(runtimeError == overrideError)
        #expect(!store.flag(flag: .materialsEnabled))
        #expect(store.flags() == [])
        #expect(logger.errors.count == 1)
    }
}
