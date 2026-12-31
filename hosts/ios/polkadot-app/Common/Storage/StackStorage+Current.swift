import Foundation
import Products
import SubstrateSdkExt
import WebKit

extension StackStorage {
    /// The storage of the stack this process runs. It comes from the same value the core starts on, so the app never
    /// runs one stack on another's data. Fixed until the next launch.
    static let current: StackStorage = {
        do {
            return try StackStorage(name: TrUAPIBundledStack.loaded.get().storageName())
        } catch {
            preconditionFailure("The Trinity stack has no readable storage name: \(error)")
        }
    }()

    /// Identifies the `WKWebsiteDataStore` with the web storage of the stack's products. `nil` is the default store.
    var websiteDataStoreId: UUID? {
        name.map { NSUUID(uuidBytes: Array(Data($0.utf8).sha256())) as UUID }
    }

    @MainActor
    var websiteDataStore: WKWebsiteDataStore {
        websiteDataStoreId.map(WKWebsiteDataStore.init(forIdentifier:)) ?? .default()
    }
}

extension ContentHashCache {
    static let shared = ContentHashCache(stack: .current)

    convenience init(stack: StackStorage) {
        self.init(suiteName: stack.key(Self.suiteName))
    }
}

extension DotNsContentStorage {
    convenience init() {
        self.init(applicationSupport: StackStorage.current.applicationSupportDirectory)
    }
}

extension ProductManifestFileStore {
    convenience init() {
        self.init(applicationSupport: StackStorage.current.applicationSupportDirectory)
    }
}

extension FileChatScriptStorage {
    convenience init() {
        self.init(applicationSupport: StackStorage.current.applicationSupportDirectory)
    }
}
