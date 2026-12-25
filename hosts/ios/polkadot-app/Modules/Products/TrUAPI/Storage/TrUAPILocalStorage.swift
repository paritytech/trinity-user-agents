import TrUAPIHost
import Foundation

protocol TrUAPILocalStoring: AnyObject, Sendable {
    var storageIdentifier: String { get }
    func keys() throws -> [String]
    func read(key: String) throws -> Data?
    func write(key: String, value: Data) throws
    func clear(key: String) throws
    func keys(prefix: String) throws -> [String]
}

/// UserDefaults-backed KV store for the TrUAPI core; values are stored as
/// raw `Data`. Product storage is product-scoped; core storage is
/// host-GLOBAL — its prefix must NOT include a product id, the auth-session
/// slot is shared across product cores.
final class TrUAPILocalStorage: TrUAPILocalStoring, @unchecked Sendable {
    private static let productKeyPrefix = "io.polkadotapp.truapi.product.store"
    private static let coreKeyPrefix = "io.polkadotapp.truapi.core"
    private static let remoteConfigKeyPrefix = "io.polkadotapp.truapi.remote-config"

    private enum StorageFailure: Error {
        case invalidValue
        case persistenceFailed
    }

    private let keyPrefix: String
    private let readPrefix: @Sendable (String) -> String
    let storageIdentifier: String
    private let defaults: UserDefaults

    convenience init(keyPrefix: String, defaults: UserDefaults, storageDomain: String) {
        self.init(keyPrefix: keyPrefix, defaults: defaults, storageDomain: storageDomain) { _ in keyPrefix }
    }

    private init(
        keyPrefix: String,
        defaults: UserDefaults,
        storageDomain: String,
        readPrefix: @escaping @Sendable (String) -> String
    ) {
        self.keyPrefix = keyPrefix
        self.readPrefix = readPrefix
        self.defaults = defaults
        storageIdentifier = "\(storageDomain)/\(keyPrefix)"
    }

    static func createProductLocalStorage(productId: ProductId) -> TrUAPILocalStorage {
        createProductLocalStorage(productId: productId, defaults: .standard, storageDomain: "UserDefaults.standard")
    }

    /// Reads go to the product the core named as the key's owner, which is
    /// another product on a granted foreign read. Writes, clears and key
    /// listings stay in `productId`'s store.
    static func createProductLocalStorage(
        productId: ProductId, defaults: UserDefaults, storageDomain: String
    ) -> TrUAPILocalStorage {
        let ownPrefix = "\(productKeyPrefix).\(productId)"
        let ownId = productId
        return TrUAPILocalStorage(keyPrefix: ownPrefix, defaults: defaults, storageDomain: storageDomain) { key in
            guard let owner = productStorageKeyOwner(key: key), owner != ownId else { return ownPrefix }
            return "\(productKeyPrefix).\(owner)"
        }
    }

    static func createCoreLocalStorage() -> TrUAPILocalStorage {
        createCoreLocalStorage(defaults: .standard, storageDomain: "UserDefaults.standard")
    }

    static func createCoreLocalStorage(defaults: UserDefaults, storageDomain: String) -> TrUAPILocalStorage {
        TrUAPILocalStorage(keyPrefix: coreKeyPrefix, defaults: defaults, storageDomain: storageDomain)
    }

    static func createRemoteConfigLocalStorage() -> TrUAPILocalStorage {
        createRemoteConfigLocalStorage(defaults: .standard, storageDomain: "UserDefaults.standard")
    }

    static func createRemoteConfigLocalStorage(defaults: UserDefaults, storageDomain: String) -> TrUAPILocalStorage {
        TrUAPILocalStorage(keyPrefix: remoteConfigKeyPrefix, defaults: defaults, storageDomain: storageDomain)
    }

    func keys() -> [String] {
        let prefix = "\(keyPrefix)."
        return defaults.dictionaryRepresentation().keys.compactMap { key in
            key.hasPrefix(prefix) ? String(key.dropFirst(prefix.count)) : nil
        }
    }

    func read(key: String) throws -> Data? {
        guard let value = defaults.object(forKey: "\(readPrefix(key)).\(key)") else { return nil }
        guard let data = value as? Data else { throw StorageFailure.invalidValue }
        return data
    }

    func write(key: String, value: Data) throws {
        defaults.set(value, forKey: storageKey(key))
        guard defaults.synchronize() else { throw StorageFailure.persistenceFailed }
    }

    func clear(key: String) throws {
        defaults.removeObject(forKey: storageKey(key))
        guard defaults.synchronize() else { throw StorageFailure.persistenceFailed }
    }

    func keys(prefix: String) throws -> [String] {
        let storePrefix = storageKey("")
        return defaults.dictionaryRepresentation().keys
            .filter { $0.hasPrefix(storePrefix + prefix) }
            .map { String($0.dropFirst(storePrefix.count)) }
    }
}

private extension TrUAPILocalStorage {
    func storageKey(_ key: String) -> String {
        "\(keyPrefix).\(key)"
    }
}
