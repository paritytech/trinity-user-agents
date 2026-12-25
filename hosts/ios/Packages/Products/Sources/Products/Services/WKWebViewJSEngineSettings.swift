import Foundation

public struct WKWebViewJSEngineSettings {
    /// The `WKWebsiteDataStore` that keeps the web storage. `nil` is the default store.
    public let websiteDataStoreId: UUID?
    public let applicationNameForUserAgent: String?

    public init(websiteDataStoreId: UUID?, applicationNameForUserAgent: String? = nil) {
        self.websiteDataStoreId = websiteDataStoreId
        self.applicationNameForUserAgent = applicationNameForUserAgent
    }
}
