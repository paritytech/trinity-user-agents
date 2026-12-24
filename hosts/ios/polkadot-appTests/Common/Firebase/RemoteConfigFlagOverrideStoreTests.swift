import Keystore_iOS
import Testing

@testable import polkadot_app

@Suite("Remote Config flag overrides")
struct RemoteConfigFlagOverrideStoreTests {
    @Test("Only on/off values are flags, and a saved override replaces the Firebase value")
    func listsOnOffValuesWithOverrideApplied() {
        let flags = RemoteConfigFlag.flags(
            remoteValues: [
                "materials_enabled": "false",
                "identity_backend_url": "https://example.invalid",
                "collectibles_enabled": "true"
            ],
            overrides: ["materials_enabled": true]
        )

        let expected = [
            RemoteConfigFlag(key: "collectibles_enabled", remoteValue: true, override: nil),
            RemoteConfigFlag(key: "materials_enabled", remoteValue: false, override: true)
        ]
        #expect(flags == expected)
        #expect(flags.map(\.value) == [true, true])
    }

    @Test("Switching a flag back to the Firebase value removes its override")
    func removesOverrideWhenValueMatchesFirebase() {
        let store = RemoteConfigFlagOverrideStore(settingsManager: InMemorySettingsManager())
        let flag = RemoteConfigFlag(key: "materials_enabled", remoteValue: false, override: nil)

        store.save(value: true, for: flag)
        #expect(store.overrides() == ["materials_enabled": true])

        store.save(value: false, for: flag)
        #expect(store.overrides() == [:])
    }
}
