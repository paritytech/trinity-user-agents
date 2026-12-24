import struct TrUAPIHost.ProductId
import Foundation
import Testing
@testable import polkadot_app

/// Class suite: a fresh instance per test gives each test its own defaults
/// suite (safe under parallel execution); deinit removes the domain.
final class TrUAPIStorageTests {
    private let defaults: UserDefaults
    private let suiteName: String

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
            defaults: defaults, storageDomain: suiteName
        )
        let value = Data([0x01, 0x02])

        try storage.write(key: "k", value: value)
        #expect(try storage.read(key: "k") == value)

        try storage.clear(key: "k")
        #expect(try storage.read(key: "k") == nil)
    }

    @Test func productStorageIsolatesProducts() throws {
        let first = TrUAPILocalStorage.createProductLocalStorage(
            productId: try! ProductId("a.dot"), defaults: defaults, storageDomain: suiteName
        )
        let second = TrUAPILocalStorage.createProductLocalStorage(
            productId: try! ProductId("b.dot"), defaults: defaults, storageDomain: suiteName
        )

        try first.write(key: "k", value: Data([0x01]))

        #expect(try second.read(key: "k") == nil)
    }

    /// The core addresses a granted foreign read with the owner's key; it must
    /// land in the owner's store, not the reader's.
    @Test func foreignReadReachesTheOwnersStorage() throws {
        let owner = TrUAPILocalStorage.createProductLocalStorage(
            productId: try! ProductId("counter.paseo"), defaults: defaults, storageDomain: suiteName
        )
        let reader = TrUAPILocalStorage.createProductLocalStorage(
            productId: try! ProductId("oracle.paseo"), defaults: defaults, storageDomain: suiteName
        )
        let key = "truapi:product-storage:v2:13:counter.paseo:anonymous:count"

        try owner.write(key: key, value: Data([0x07]))

        #expect(try reader.read(key: key) == Data([0x07]))
    }

    /// Only reads follow the owner in the key, so a write or clear addressed at
    /// another product can never land in that product's store.
    @Test func writesAndClearsStayInTheCallersStore() throws {
        let owner = TrUAPILocalStorage.createProductLocalStorage(
            productId: try! ProductId("counter.paseo"), defaults: defaults, storageDomain: suiteName
        )
        let other = TrUAPILocalStorage.createProductLocalStorage(
            productId: try! ProductId("oracle.paseo"), defaults: defaults, storageDomain: suiteName
        )
        let key = "truapi:product-storage:v2:13:counter.paseo:anonymous:count"
        try owner.write(key: key, value: Data([0x01]))

        try other.write(key: key, value: Data([0x02]))
        try other.clear(key: key)

        #expect(try owner.read(key: key) == Data([0x01]))
    }

    @Test func ownKeysKeepTheirPhysicalKey() throws {
        let storage = TrUAPILocalStorage.createProductLocalStorage(
            productId: try! ProductId("counter.paseo"), defaults: defaults, storageDomain: suiteName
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
            defaults: defaults, storageDomain: suiteName
        )
        let other = TrUAPILocalStorage.createProductLocalStorage(
            productId: try! ProductId("oracle.paseo"),
            defaults: defaults, storageDomain: suiteName
        )
        let prefix = "truapi:product-storage:v1:13:counter.paseo:"
        try storage.write(key: "\(prefix)count", value: Data([0x01]))
        try storage.write(key: "truapi:product-storage:v2:13:counter.paseo:anonymous:count", value: Data([0x02]))
        try other.write(key: "\(prefix)total", value: Data([0x03]))

        #expect(try storage.keys(prefix: prefix) == ["\(prefix)count"])
    }

    @Test func coreStorageRoundTrip() throws {
        let storage = TrUAPILocalStorage.createCoreLocalStorage(defaults: defaults, storageDomain: suiteName)
        let key = Data([0x00]).toHex() // CoreStorageKey.AuthSession
        let value = Data([0xAA])

        try storage.write(key: key, value: value)
        #expect(try storage.read(key: key) == value)

        try storage.clear(key: key)
        #expect(try storage.read(key: key) == nil)
    }

    @Test func coreStorageIsolatedFromProductStorage() throws {
        let core = TrUAPILocalStorage.createCoreLocalStorage(defaults: defaults, storageDomain: suiteName)
        let product = TrUAPILocalStorage.createProductLocalStorage(
            productId: try! ProductId("test.product.dot"),
            defaults: defaults, storageDomain: suiteName
        )

        try core.write(key: "k", value: Data([0x01]))

        #expect(try product.read(key: "k") == nil)
    }

    @Test func coreStorageIdentityIsStableAcrossAdapters() throws {
        let first = TrUAPILocalStorage.createCoreLocalStorage(defaults: defaults, storageDomain: suiteName)
        let second = TrUAPILocalStorage.createCoreLocalStorage(defaults: defaults, storageDomain: suiteName)
        #expect(first.storageIdentifier == second.storageIdentifier)
        let otherSuite = "\(suiteName).other"
        let otherDefaults = try #require(UserDefaults(suiteName: otherSuite))
        defer { otherDefaults.removePersistentDomain(forName: otherSuite) }
        let other = TrUAPILocalStorage.createCoreLocalStorage(defaults: otherDefaults, storageDomain: otherSuite)
        #expect(first.storageIdentifier != other.storageIdentifier)
    }

    @Test func invalidCoreStorageValueFailsClosed() throws {
        let storage = TrUAPILocalStorage.createCoreLocalStorage(defaults: defaults, storageDomain: suiteName)
        defaults.set("invalid", forKey: "io.polkadotapp.truapi.core.permission")
        #expect(throws: (any Error).self) { try storage.read(key: "permission") }
    }
}
