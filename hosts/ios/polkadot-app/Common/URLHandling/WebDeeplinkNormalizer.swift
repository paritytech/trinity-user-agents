import Foundation
import Products
import TrUAPIHost

protocol WebDeeplinkNormalizing {
    func appSchemeDeeplink(from url: URL) -> URL?
}

/// Rewrites a link on the stack's bare share host to the app scheme deeplink, taking the action from the first path
/// segment (`https://dot.li/pay?x=1` -> `polkadotapp://pay?x=1`). A product share link on that host
/// (`https://dot.li/app.dim2`) is left to the product link handlers.
struct WebDeeplinkNormalizer: WebDeeplinkNormalizing {
    private let appScheme: String
    private let stack: Stack?
    private let shareHosts: Set<String>
    private let webSchemes: Set<String> = ["https", "http"]

    init(
        appScheme: String = AppConfig.DeepLink.scheme,
        stack: Stack? = TrUAPIBundledStack.opened
    ) {
        self.appScheme = appScheme
        self.stack = stack
        shareHosts = Set(stack?.productShareHosts() ?? [])
    }

    func appSchemeDeeplink(from url: URL) -> URL? {
        guard
            let scheme = url.scheme?.lowercased(),
            webSchemes.contains(scheme),
            let host = url.host()?.lowercased(),
            shareHosts.contains(host),
            stack?.parseProductLink(input: url.absoluteString) == nil,
            var components = URLComponents(url: url, resolvingAgainstBaseURL: false)
        else {
            return nil
        }

        let segments = components.path.split(separator: "/").map(String.init)

        guard let action = segments.first else {
            return nil
        }

        let rest = segments.dropFirst()

        components.scheme = appScheme
        components.host = action
        components.path = rest.isEmpty ? "" : "/" + rest.joined(separator: "/")

        return components.url
    }
}
