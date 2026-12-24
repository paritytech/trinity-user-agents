import Foundation
import Keystore_iOS

struct RemoteConfigFlagOverrideStore {
    private let settingsManager: SettingsManagerProtocol
    private let key = SettingsKey.remoteConfigFlagOverrides.rawValue

    init(settingsManager: SettingsManagerProtocol = SettingsManager.shared) {
        self.settingsManager = settingsManager
    }

    func overrides() -> [String: Bool] {
        settingsManager.anyValue(for: key) as? [String: Bool] ?? [:]
    }

    func save(value: Bool, for flag: RemoteConfigFlag) {
        var overrides = overrides()
        overrides[flag.key] = value == flag.remoteValue ? nil : value
        settingsManager.set(anyValue: overrides, for: key)
    }
}
