import Foundation
import Keystore_iOS
import SubstrateSdk
import TrUAPIHost

/// Keychain-backed secrets the Rust core keeps encrypted at rest. `Keychain()`
/// items are `ThisDeviceOnly`, so they never reach another device.
final class TrUAPIEncryptedStorage: @unchecked Sendable {
    private static let keyPrefix = "truapi.encrypted."
    private static let deviceKey = deviceEncryptionStorageKey()

    private let keychain: KeystoreProtocol
    private let deviceKeys: DeviceEncryptionStoring

    init(keychain: KeystoreProtocol = Keychain(), deviceKeys: DeviceEncryptionStoring = DeviceEncryptionStorage()) {
        self.keychain = keychain
        self.deviceKeys = deviceKeys
    }

    func migrateDeviceKey(from storage: TrUAPILocalStoring) throws {
        guard let stored = try storage.read(key: Self.deviceKey.toHex()) else { return }
        guard stored.count == 32 else { throw DeviceKeyError.invalidLength }
        if try read(key: Self.deviceKey) == nil {
            try keychain.addKey(stored, with: deviceKeys.keyTag)
        }
        try clearDeviceKeyFromSettings(storage, afterVerifying: stored)
    }

    func importDeviceKey(_ key: Data, settings: TrUAPILocalStoring) throws {
        try write(key: Self.deviceKey, value: key)
        try clearDeviceKeyFromSettings(settings, afterVerifying: key)
    }

    private func clearDeviceKeyFromSettings(_ storage: TrUAPILocalStoring, afterVerifying key: Data) throws {
        guard try read(key: Self.deviceKey) == key else { throw DeviceKeyError.verificationFailed }
        try storage.clear(key: Self.deviceKey.toHex())
    }

    private enum DeviceKeyError: Error {
        case invalidLength
        case verificationFailed
    }

    /// Only a missing item reads as `nil`; a Keychain that cannot be read
    /// (locked before first unlock, say) throws, so the core never mistakes it
    /// for a lost secret.
    func read(key: Data) throws -> Data? {
        let identifier = identifier(for: key)
        do {
            return try keychain.fetchKey(for: identifier)
        } catch KeystoreError.noKeyFound {
            return nil
        }
    }

    /// Stores `value`, replacing an earlier value under the same key.
    func write(key: Data, value: Data) throws {
        let identifier = identifier(for: key)
        try keychain.saveKey(value, with: identifier)
    }

    /// Deletes the value under `key`; deleting a missing one succeeds.
    func delete(key: Data) throws {
        try keychain.deleteKeyIfExists(for: identifier(for: key))
    }

    private func identifier(for key: Data) -> String {
        key == Self.deviceKey ? deviceKeys.keyTag : Self.keyPrefix + key.toHex()
    }
}
