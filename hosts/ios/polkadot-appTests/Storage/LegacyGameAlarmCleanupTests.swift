import Foundation
import Keystore_iOS
import Testing

@testable import polkadot_app

struct LegacyGameAlarmCleanupTests {
    private let settings = InMemorySettingsManager()

    @Test("the native game's notification time goes, other settings stay")
    func removesNotificationTime() {
        settings.set(value: 1, for: "gameStartNotificationDate")
        settings.set(value: "alice", for: SettingsKey.username.rawValue)

        LegacyGameAlarmCleanup.run(
            settingsManager: settings,
            localNotificationService: MockUserNotificationService()
        )

        #expect(settings.integer(for: "gameStartNotificationDate") == nil)
        #expect(settings.string(for: SettingsKey.username.rawValue) == "alice")
    }
}
