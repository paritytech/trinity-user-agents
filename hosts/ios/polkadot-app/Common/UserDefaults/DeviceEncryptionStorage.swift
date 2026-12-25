import Foundation

protocol DeviceEncryptionStoring {
    var deviceEncryptId: String { get }
}

final class DeviceEncryptionStorage: DeviceEncryptionStoring {
    private let userDefaults: UserDefaults
    private let key: String

    init(userDefaults: UserDefaults = SharedContainerGroup.userDefaults, stack: StackStorage = .current) {
        self.userDefaults = userDefaults
        key = stack.key(SettingsKey.deviceEncryptId.rawValue)
    }

    var deviceEncryptId: String {
        if let existingId = userDefaults.string(forKey: key) {
            return existingId
        }

        let newId = UUID().uuidString
        userDefaults.set(newId, forKey: key)
        return newId
    }
}
