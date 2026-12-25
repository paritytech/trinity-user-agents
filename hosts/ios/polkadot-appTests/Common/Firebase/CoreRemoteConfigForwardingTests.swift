import Testing
import TrUAPIHost

@testable import polkadot_app

@Suite("Remote Config values forwarded to the core")
struct CoreRemoteConfigForwardingTests {
    /// Each forward replaces everything the core held, and the core reads a key it holds nothing for as
    /// not configured. A key Firebase lacks must therefore be left out, not sent as an empty string.
    @Test("Only the keys the core declares and Firebase holds are forwarded")
    func forwardsDeclaredKeysFirebaseHolds() {
        let store = CoreRemoteConfigStore.open(storage: nil)
        let firebase = [
            "collectibles_enabled": "true",
            "app_update_minimum_build_ios": "1120",
            "identity_backend_url": "",
            "unknown_to_the_core": "dropped"
        ]

        store.forwardRemoteValues { firebase[$0] }

        let held = Dictionary(uniqueKeysWithValues: store.states().compactMap { state in
            state.remote.map { (state.name, $0) }
        })
        let expected: [String: CoreRemoteConfigValue] = [
            "collectibles_enabled": .bool(true),
            "app_update_minimum_build_ios": .number(1_120),
            "identity_backend_url": .text("")
        ]
        #expect(held == expected)
    }

    @Test("The first read after a restart uses saved overrides until this device is reset")
    func firstReadAfterRestart() throws {
        let storage = try TestCoreStorage()
        let key = CoreRemoteConfig.appUpdateMinimumBuildIos
        let first = storage.open()
        try first.setOverride(key: key, value: .number(135))
        try first.setOverride(key: .materialsEnabled, value: .bool(true))
        #expect(storage.runtimeStorage().keys().isEmpty)

        let restarted = storage.open()
        restarted.forwardRemoteValues { $0 == "app_update_minimum_build_ios" ? "120" : nil }
        #expect(restarted.number(key) == 135)
        #expect(restarted.isOn(.materialsEnabled))

        try restarted.clearOverrides()
        #expect(restarted.number(key) == 120)
        #expect(!restarted.isOn(.materialsEnabled))
        #expect(storage.open().states().allSatisfy { $0.overridden == nil })
    }

    @Test("Unreadable host storage leaves Firebase and defaults available without a runtime")
    func unavailableStorage() {
        let store = CoreRemoteConfigStore.open(storage: RemoteConfigStorageBackend(storage: FailingProductStorage()))
        store.forwardRemoteValues { $0 == "app_update_minimum_build_ios" ? "120" : nil }
        #expect(store.number(.appUpdateMinimumBuildIos) == 120)
        #expect(throws: NativeRemoteConfigOverrideError.self) {
            try store.setOverride(key: .appUpdateMinimumBuildIos, value: .number(135))
        }
        #expect(store.number(.appUpdateMinimumBuildIos) == 120)
        #expect(!store.isOn(.materialsEnabled))
    }
}
