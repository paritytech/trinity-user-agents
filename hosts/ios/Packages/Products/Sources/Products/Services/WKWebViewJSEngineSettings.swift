import Foundation

public struct WKWebViewJSEngineSettings {
    public let usesPersistentLocalStorage: Bool
    /// The `WKWebsiteDataStore` that keeps the persistent storage. `nil` is the default store.
    public let websiteDataStoreId: UUID?
    public let applicationNameForUserAgent: String?

    public init(
        usesPersistentLocalStorage: Bool = true,
        websiteDataStoreId: UUID? = nil,
        applicationNameForUserAgent: String? = nil
    ) {
        self.usesPersistentLocalStorage = usesPersistentLocalStorage
        self.websiteDataStoreId = websiteDataStoreId
        self.applicationNameForUserAgent = applicationNameForUserAgent
    }
}
