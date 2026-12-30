import Foundation
import TrUAPIHost
import SubstrateSdk

/// Adapts a product-scoped ``TrUAPILocalStoring`` (String keys) to the
/// TrUAPIHost `HostStorageBackend`. Plain Swift errors surface as the
/// FFI `HostLocalStorageReadError` the rust core expects.
final class ProductStorageBackend: HostStorageBackend, @unchecked Sendable {
    private let storage: TrUAPILocalStoring

    init(storage: TrUAPILocalStoring) {
        self.storage = storage
    }

    func read(key: String) throws -> Data? {
        try withStorageError { try storage.read(key: key) }
    }

    func write(key: String, value: Data) throws {
        try withStorageError { try storage.write(key: key, value: value) }
    }

    func clear(key: String) throws {
        try withStorageError { try storage.clear(key: key) }
    }

    func keys(prefix: String) throws -> [String] {
        try withStorageError { try storage.keys(prefix: prefix) }
    }
}

/// Adapts the host-global core ``TrUAPILocalStoring`` to
/// `HostCoreStorage`. Core keys are SCALE-encoded `Data`; they are
/// hex-encoded for the underlying String-keyed store. Plain Swift errors
/// surface as `HostRejection`.
final class CoreStorageBackend: HostCoreStorage, @unchecked Sendable {
    private let storage: TrUAPILocalStoring

    init(storage: TrUAPILocalStoring) {
        self.storage = storage
    }

    func read(key: Data) throws -> Data? {
        try withHostRejection { try storage.read(key: key.toHex()) }
    }

    func write(key: Data, value: Data) throws {
        try withHostRejection { try storage.write(key: key.toHex(), value: value) }
    }

    func clear(key: Data) throws {
        try withHostRejection { try storage.clear(key: key.toHex()) }
    }
}

/// Product storage for the process-wide runtime, whose calls act for no
/// product, such as storing what a provider kept outside the core. Each key
/// goes to the store of the product the core named as its owner; a key naming
/// none is refused, and no keys are listed.
final class OwnerStorageBackend: HostStorageBackend, @unchecked Sendable {
    private let defaults: UserDefaults

    init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
    }

    func read(key: String) throws -> Data? {
        try productStorageKeyOwner(key: key).flatMap { try store(of: $0).read(key: key) }
    }

    func write(key: String, value: Data) throws {
        try ownerStore(key).write(key: key, value: value)
    }

    func clear(key: String) throws {
        try ownerStore(key).clear(key: key)
    }

    func keys(prefix _: String) throws -> [String] { [] }
}

private extension OwnerStorageBackend {
    func ownerStore(_ key: String) throws -> ProductStorageBackend {
        guard let owner = productStorageKeyOwner(key: key) else {
            throw HostLocalStorageReadError.Unknown(reason: "no product owns this key")
        }
        return store(of: owner)
    }

    func store(of owner: ProductId) -> ProductStorageBackend {
        ProductStorageBackend(
            storage: TrUAPILocalStorage.createProductLocalStorage(productId: owner, defaults: defaults)
        )
    }
}

// MARK: - FFI error mapping

private func withHostRejection<T>(_ body: () throws -> T) throws -> T {
    do {
        return try body()
    } catch let error as HostRejection {
        throw error
    } catch {
        throw HostRejection.Rejected(reason: "\(error)")
    }
}

private func withStorageError<T>(_ body: () throws -> T) throws -> T {
    do {
        return try body()
    } catch let error as HostLocalStorageReadError {
        throw error
    } catch {
        throw HostLocalStorageReadError.Unknown(reason: "\(error)")
    }
}
