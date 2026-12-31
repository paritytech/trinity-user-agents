import Foundation
import Keystore_iOS

/// The settings of one stack. A setting every stack shares goes through `SettingsManager.shared` instead.
final class StackSettingsManager: SettingsManagerProtocol {
    static let shared = StackSettingsManager()

    private let settingsManager: SettingsManagerProtocol
    private let stack: StackStorage

    init(settingsManager: SettingsManagerProtocol = SettingsManager.shared, stack: StackStorage = .current) {
        self.settingsManager = settingsManager
        self.stack = stack
    }

    func set(value: Bool, for key: String) { settingsManager.set(value: value, for: stack.key(key)) }
    func set(value: Int, for key: String) { settingsManager.set(value: value, for: stack.key(key)) }
    func set(value: Double, for key: String) { settingsManager.set(value: value, for: stack.key(key)) }
    func set(value: String, for key: String) { settingsManager.set(value: value, for: stack.key(key)) }
    func set(value: Data, for key: String) { settingsManager.set(value: value, for: stack.key(key)) }
    func set(anyValue: Any, for key: String) { settingsManager.set(anyValue: anyValue, for: stack.key(key)) }
    func bool(for key: String) -> Bool? { settingsManager.bool(for: stack.key(key)) }
    func integer(for key: String) -> Int? { settingsManager.integer(for: stack.key(key)) }
    func double(for key: String) -> Double? { settingsManager.double(for: stack.key(key)) }
    func string(for key: String) -> String? { settingsManager.string(for: stack.key(key)) }
    func data(for key: String) -> Data? { settingsManager.data(for: stack.key(key)) }
    func anyValue(for key: String) -> Any? { settingsManager.anyValue(for: stack.key(key)) }
    func removeValue(for key: String) { settingsManager.removeValue(for: stack.key(key)) }

    /// Removes everything in the standard UserDefaults, for every stack and the shared settings too.
    func removeAll() { settingsManager.removeAll() }
}
