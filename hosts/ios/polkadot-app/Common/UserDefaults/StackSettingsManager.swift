import Foundation
import Keystore_iOS

/// The settings of one stack. Values that ``SettingsKey/isSharedByStacks`` names are read and written where
/// `SettingsManager` keeps them, and every other key, one built at runtime included, belongs to the stack.
final class StackSettingsManager: SettingsManagerProtocol {
    static let shared = StackSettingsManager()

    private let settingsManager: SettingsManagerProtocol
    private let stack: StackStorage

    init(settingsManager: SettingsManagerProtocol = SettingsManager.shared, stack: StackStorage = .current) {
        self.settingsManager = settingsManager
        self.stack = stack
    }

    func set(value: Bool, for key: String) { settingsManager.set(value: value, for: stored(key)) }
    func set(value: Int, for key: String) { settingsManager.set(value: value, for: stored(key)) }
    func set(value: Double, for key: String) { settingsManager.set(value: value, for: stored(key)) }
    func set(value: String, for key: String) { settingsManager.set(value: value, for: stored(key)) }
    func set(value: Data, for key: String) { settingsManager.set(value: value, for: stored(key)) }
    func set(anyValue: Any, for key: String) { settingsManager.set(anyValue: anyValue, for: stored(key)) }
    func bool(for key: String) -> Bool? { settingsManager.bool(for: stored(key)) }
    func integer(for key: String) -> Int? { settingsManager.integer(for: stored(key)) }
    func double(for key: String) -> Double? { settingsManager.double(for: stored(key)) }
    func string(for key: String) -> String? { settingsManager.string(for: stored(key)) }
    func data(for key: String) -> Data? { settingsManager.data(for: stored(key)) }
    func anyValue(for key: String) -> Any? { settingsManager.anyValue(for: stored(key)) }
    func removeValue(for key: String) { settingsManager.removeValue(for: stored(key)) }

    /// Removes the settings of every stack.
    func removeAll() { settingsManager.removeAll() }
}

private extension StackSettingsManager {
    func stored(_ key: String) -> String {
        if let setting = SettingsKey(rawValue: key), setting.isSharedByStacks { return key }

        return stack.key(key)
    }
}
