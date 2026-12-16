import Testing
import Keystore_iOS
@testable import polkadot_app

@Suite("TabBarAlwaysShownStore")
struct TabBarAlwaysShownStoreTests {
    @Test("A user who never touched the setting keeps the Docklet shown")
    func defaultsToAlwaysShown() async throws {
        let store = TabBarAlwaysShownStore(settingsManager: InMemorySettingsManager())

        #expect(try await firstValue(of: store) == true)
    }

    @Test("Auto-hide turned on survives a relaunch")
    func storedAutoHideWins() async throws {
        let settings = InMemorySettingsManager()
        TabBarAlwaysShownStore(settingsManager: settings).save(isEnabled: false)

        let relaunched = TabBarAlwaysShownStore(settingsManager: settings)

        #expect(try await firstValue(of: relaunched) == false)
    }
}

private extension TabBarAlwaysShownStoreTests {
    func firstValue(of store: TabBarAlwaysShownStore) async throws -> Bool? {
        for try await value in store.stream() {
            return value
        }
        return nil
    }
}
