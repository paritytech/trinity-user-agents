import struct TrUAPIHost.ProductId
import Foundation
import Keystore_iOS
import KeyDerivation
import Testing
@testable import polkadot_app

/// Class suite: a fresh instance per test gives each test its own defaults
/// suite (safe under parallel execution); deinit removes the domain.
final class TrUAPIStorageTests {
    private let defaults: UserDefaults
    private let suiteName: String
    private let deviceSlot = Data([0x09])

    init() throws {
        suiteName = "io.polkadotapp.tests.truapi-storage.\(UUID().uuidString)"
        defaults = try #require(UserDefaults(suiteName: suiteName))
    }

    deinit {
        defaults.removePersistentDomain(forName: suiteName)
    }

    @Test func productStorageRoundTrip() throws {
        let storage = TrUAPILocalStorage.createProductLocalStorage(
            productId: try! ProductId("test.product.dot"),
            defaults: defaults
        )
        let value = Data([0x01, 0x02])

        try storage.write(key: "k", value: value)
        #expect(try storage.read(key: "k") == value)

        try storage.clear(key: "k")
        #expect(try storage.read(key: "k") == nil)
    }

    @Test func productStorageIsolatesProducts() throws {
        let first = TrUAPILocalStorage.createProductLocalStorage(productId: try! ProductId("a.dot"), defaults: defaults)
        let second = TrUAPILocalStorage.createProductLocalStorage(
            productId: try! ProductId("b.dot"),
            defaults: defaults
        )

        try first.write(key: "k", value: Data([0x01]))

        #expect(try second.read(key: "k") == nil)
    }

    /// The core addresses a granted foreign read with the owner's key; it must
    /// land in the owner's store, not the reader's.
    @Test func foreignReadReachesTheOwnersStorage() throws {
        let owner = TrUAPILocalStorage.createProductLocalStorage(
            productId: try! ProductId("counter.paseo"),
            defaults: defaults
        )
        let reader = TrUAPILocalStorage.createProductLocalStorage(
            productId: try! ProductId("oracle.paseo"),
            defaults: defaults
        )
        let key = "truapi:product-storage:v2:13:counter.paseo:anonymous:count"

        try owner.write(key: key, value: Data([0x07]))

        #expect(try reader.read(key: key) == Data([0x07]))
    }

    /// Only reads follow the owner in the key, so a write or clear addressed at
    /// another product can never land in that product's store.
    @Test func writesAndClearsStayInTheCallersStore() throws {
        let owner = TrUAPILocalStorage.createProductLocalStorage(
            productId: try! ProductId("counter.paseo"),
            defaults: defaults
        )
        let other = TrUAPILocalStorage.createProductLocalStorage(
            productId: try! ProductId("oracle.paseo"),
            defaults: defaults
        )
        let key = "truapi:product-storage:v2:13:counter.paseo:anonymous:count"
        try owner.write(key: key, value: Data([0x01]))

        try other.write(key: key, value: Data([0x02]))
        try other.clear(key: key)

        #expect(try owner.read(key: key) == Data([0x01]))
    }

    @Test func ownKeysKeepTheirPhysicalKey() throws {
        let storage = TrUAPILocalStorage.createProductLocalStorage(
            productId: try! ProductId("counter.paseo"),
            defaults: defaults
        )
        let key = "truapi:product-storage:v2:13:counter.paseo:anonymous:count"

        try storage.write(key: key, value: Data([0x01]))

        #expect(defaults.data(forKey: "io.polkadotapp.truapi.product.store.counter.paseo.\(key)") == Data([0x01]))
    }

    /// The core lists a product's unscoped keys to move or clear their
    /// values, so a listing holds only the caller's own keys.
    @Test func keysListOnlyTheCallersKeysUnderThePrefix() throws {
        let storage = TrUAPILocalStorage.createProductLocalStorage(
            productId: try! ProductId("counter.paseo"),
            defaults: defaults
        )
        let other = TrUAPILocalStorage.createProductLocalStorage(
            productId: try! ProductId("oracle.paseo"),
            defaults: defaults
        )
        let prefix = "truapi:product-storage:v1:13:counter.paseo:"
        try storage.write(key: "\(prefix)count", value: Data([0x01]))
        try storage.write(key: "truapi:product-storage:v2:13:counter.paseo:anonymous:count", value: Data([0x02]))
        try other.write(key: "\(prefix)total", value: Data([0x03]))

        #expect(try storage.keys(prefix: prefix) == ["\(prefix)count"])
    }

    private func makeSecrets(keychain: KeystoreProtocol = InMemoryKeychain()) -> TrUAPIEncryptedStorage {
        TrUAPIEncryptedStorage(keychain: keychain, deviceKeys: DeviceEncryptionStorage(userDefaults: defaults))
    }

    @Test func deviceTransferAndTheCoreShareOneKeychainItem() throws {
        let keychain = InMemoryKeychain()
        let storage = makeSecrets(keychain: keychain)
        let deviceId = DeviceEncryptionStorage(userDefaults: defaults).deviceEncryptId
        let tag = KeystoreTag.deviceEncryptionKeyTag(for: deviceId)
        let transferred = Data(repeating: 3, count: 32)
        let local = TrUAPILocalStorage.createCoreLocalStorage(defaults: defaults)
        try local.write(key: deviceSlot.toHex(), value: Data(repeating: 2, count: 32))

        try storage.importDeviceKey(transferred, settings: local)

        #expect(try local.read(key: deviceSlot.toHex()) == nil)
        #expect(try storage.read(key: deviceSlot) == transferred)
        let replacement = Data(repeating: 4, count: 32)
        try storage.write(key: deviceSlot, value: replacement)
        #expect(try keychain.fetchKey(for: tag) == replacement)
        try storage.delete(key: deviceSlot)
        #expect(try !keychain.checkKey(for: tag))
    }

    @Test(arguments: [false, true])
    func upgradePreservesTheDeviceKeyEvenAfterAnInterruptedCopy(alreadySaved: Bool) throws {
        let local = TrUAPILocalStorage.createCoreLocalStorage(defaults: defaults)
        let storage = makeSecrets()
        let original = Data(repeating: 3, count: 32)
        try local.write(key: deviceSlot.toHex(), value: original)
        if alreadySaved {
            try storage.write(key: deviceSlot, value: original)
        }

        try storage.migrateDeviceKey(from: local)
        try storage.migrateDeviceKey(from: local)

        #expect(try storage.read(key: deviceSlot) == original)
        #expect(try local.read(key: deviceSlot.toHex()) == nil)
    }

    @Test func retryCannotEraseEitherCopyOfConflictingDeviceKeys() throws {
        let local = TrUAPILocalStorage.createCoreLocalStorage(defaults: defaults)
        let storage = makeSecrets()
        let original = Data(repeating: 3, count: 32)
        let conflicting = Data(repeating: 4, count: 32)
        try local.write(key: deviceSlot.toHex(), value: original)
        try storage.write(key: deviceSlot, value: conflicting)

        #expect(throws: (any Error).self) { try storage.migrateDeviceKey(from: local) }
        #expect(throws: (any Error).self) { try storage.migrateDeviceKey(from: local) }
        #expect(try local.read(key: deviceSlot.toHex()) == original)
        #expect(try storage.read(key: deviceSlot) == conflicting)
    }

    @Test func malformedDeviceKeyStopsUpgradeWithoutErasingTheOnlyCopy() throws {
        let local = TrUAPILocalStorage.createCoreLocalStorage(defaults: defaults)
        let storage = makeSecrets()
        let malformed = Data([0x01])
        try local.write(key: deviceSlot.toHex(), value: malformed)

        #expect(throws: (any Error).self) { try storage.migrateDeviceKey(from: local) }
        #expect(try local.read(key: deviceSlot.toHex()) == malformed)
        #expect(try storage.read(key: deviceSlot) == nil)
    }

    @Test func wrongPreferenceTypeCannotTriggerDeviceKeyGeneration() throws {
        let local = TrUAPILocalStorage.createCoreLocalStorage(defaults: defaults)
        let storage = makeSecrets()
        let key = "io.polkadotapp.truapi.core.\(deviceSlot.toHex())"
        defaults.set("invalid", forKey: key)

        #expect(throws: CocoaError.self) { try storage.migrateDeviceKey(from: local) }
        #expect(defaults.string(forKey: key) == "invalid")
    }

    @Test func settingsStorageRoundTrip() throws {
        let storage = TrUAPILocalStorage.createCoreLocalStorage(defaults: defaults)
        let key = Data([0x16]).toHex()
        let value = Data([0xAA])

        try storage.write(key: key, value: value)
        #expect(try storage.read(key: key) == value)

        try storage.clear(key: key)
        #expect(try storage.read(key: key) == nil)
    }

    @Test func settingsStorageIsolatedFromProductStorage() throws {
        let core = TrUAPILocalStorage.createCoreLocalStorage(defaults: defaults)
        let product = TrUAPILocalStorage.createProductLocalStorage(
            productId: try! ProductId("test.product.dot"),
            defaults: defaults
        )

        try core.write(key: "k", value: Data([0x01]))

        #expect(try product.read(key: "k") == nil)
    }
}
