import Foundation
import Testing
import TrUAPIHost

@testable import polkadot_app

@Suite("App core flag store")
struct AppCoreFlagStoreTests {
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
        #expect((store.flag(flag: .materialsEnabled), store.flags(), logger.errors.count) == (false, [], 1))
    }
}
