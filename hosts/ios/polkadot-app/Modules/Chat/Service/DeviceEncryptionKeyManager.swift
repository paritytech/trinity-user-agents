import Foundation
import CryptoKit
import Keystore_iOS
import TrUAPIHost

protocol DeviceEncryptionKeyManaging {
    func getOrCreatePrivateKey() throws -> Curve25519.KeyAgreement.PrivateKey
    func getPublicKey() throws -> Data
    func importPrivateKey(_ rawKey: Data) throws
}

enum DeviceEncryptionKeyError: Error {
    case runtimeProviderMissing
}

/// This device's X25519 encryption key, kept by the TrUAPI core so chat and device sync encrypt
/// with the key the core names in `SessionUiInfo.deviceEncPublicKey`.
final class DeviceEncryptionKeyManager: DeviceEncryptionKeyManaging {
    static let shared = DeviceEncryptionKeyManager()

    private let encryptedStorage: TrUAPIEncryptedStorage
    private let runtimeProvider: () -> TrUAPIHostRuntimeProviding?

    init(
        encryptedStorage: TrUAPIEncryptedStorage = TrUAPIEncryptedStorage(keychain: Keychain()),
        runtimeProvider: @escaping () -> TrUAPIHostRuntimeProviding? = { RootDependencyLocator.getDependency() }
    ) {
        self.encryptedStorage = encryptedStorage
        self.runtimeProvider = runtimeProvider
    }

    func getOrCreatePrivateKey() throws -> Curve25519.KeyAgreement.PrivateKey {
        guard let runtimeProvider = runtimeProvider() else {
            throw DeviceEncryptionKeyError.runtimeProviderMissing
        }
        let key = try runtimeProvider.sharedRuntime().deviceEncryptionKey()
        return try Curve25519.KeyAgreement.PrivateKey(rawRepresentation: key)
    }

    func getPublicKey() throws -> Data {
        try getOrCreatePrivateKey().publicKey.rawRepresentation
    }

    func importPrivateKey(_ rawKey: Data) throws {
        let privateKey = try Curve25519.KeyAgreement.PrivateKey(rawRepresentation: rawKey)

        if let runtimeProvider = runtimeProvider() {
            try runtimeProvider.sharedRuntime().replaceDeviceEncryptionKey(secret: privateKey.rawRepresentation)
        } else {
            try encryptedStorage.importDeviceKey(
                privateKey.rawRepresentation,
                settings: TrUAPILocalStorage.createCoreLocalStorage()
            )
        }
    }
}
