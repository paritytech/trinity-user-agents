import WebKit

public typealias WebsiteDataStoreProvider = @MainActor () -> WKWebsiteDataStore

public struct WKWebViewJSEngineSettings {
    public let websiteDataStoreProvider: WebsiteDataStoreProvider
    public let applicationNameForUserAgent: String?

    public init(
        websiteDataStoreProvider: @escaping WebsiteDataStoreProvider,
        applicationNameForUserAgent: String? = nil
    ) {
        self.websiteDataStoreProvider = websiteDataStoreProvider
        self.applicationNameForUserAgent = applicationNameForUserAgent
    }
}
