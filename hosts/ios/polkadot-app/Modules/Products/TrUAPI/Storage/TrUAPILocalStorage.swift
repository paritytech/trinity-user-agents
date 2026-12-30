import TrUAPIHost
import Foundation

protocol TrUAPILocalStoring: AnyObject, Sendable {
    func read(key: String) throws -> Data?
    func write(key: String, value: Data) throws
    func clear(key: String) throws
    func keys(prefix: String) throws -> [String]
}

/// Product storage is scoped to a product. Settings are shared by the host.
final class TrUAPILocalStorage: TrUAPILocalStoring, @unchecked Sendable {
    private static let productKeyPrefix = "io.polkadotapp.truapi.product.store"
    private static let coreKeyPrefix = "io.polkadotapp.truapi.core"

    private let keyPrefix: String
    private let readPrefix: @Sendable (String) -> String
    private let defaults: UserDefaults

    convenience init(keyPrefix: String, defaults: UserDefaults) {
        self.init(keyPrefix: keyPrefix, defaults: defaults) { _ in keyPrefix }
    }

    private init(
        keyPrefix: String,
        defaults: UserDefaults,
        readPrefix: @escaping @Sendable (String) -> String
    ) {
        self.keyPrefix = keyPrefix
        self.readPrefix = readPrefix
        self.defaults = defaults
    }

    /// Reads go to the product the core named as the key's owner, which is
    /// another product on a granted foreign read. Writes, clears and key
    /// listings stay in `productId`'s store.
    static func createProductLocalStorage(
        productId: ProductId,
        defaults: UserDefaults = .standard
    ) -> TrUAPILocalStorage {
        let ownPrefix = "\(productKeyPrefix).\(productId)"
        let ownId = productId
        return TrUAPILocalStorage(keyPrefix: ownPrefix, defaults: defaults) { key in
            guard let owner = productStorageKeyOwner(key: key), owner != ownId else { return ownPrefix }
            return "\(productKeyPrefix).\(owner)"
        }
    }

    static func createCoreLocalStorage(
        defaults: UserDefaults = .standard
    ) -> TrUAPILocalStorage {
        TrUAPILocalStorage(keyPrefix: coreKeyPrefix, defaults: defaults)
    }

    func read(key: String) throws -> Data? {
        let name = "\(readPrefix(key)).\(key)"
        guard keyPrefix == Self.coreKeyPrefix else { return defaults.data(forKey: name) }
        guard let value = defaults.object(forKey: name) else { return nil }
        guard let data = value as? Data else { throw CocoaError(.coderReadCorrupt) }
        return data
    }

    func write(key: String, value: Data) throws {
        defaults.set(value, forKey: storageKey(key))
    }

    func clear(key: String) throws {
        defaults.removeObject(forKey: storageKey(key))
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
