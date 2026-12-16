import Foundation

public protocol ProductHostProviding: Sendable {
    /// Sync construction from an already-suffixed host string.
    func host(rawString: String) -> ProductHost?
    func host(url: URL) -> ProductHost?
    func host(navigationDestination: String) -> ProductHost?
    func page(url: URL) -> ProductPage?
    func page(navigationDestination: String) -> ProductPage?

    /// Sync construction from a bare label ("browse"); appends the stack's TLD first.
    func host(label: String) -> ProductHost?
}

public final class ProductHostFactory: ProductHostProviding {
    private let tld: String

    public init(tld: String) {
        self.tld = tld
    }

    public func host(rawString: String) -> ProductHost? {
        ProductHost.parse(rawString, tld: tld)
    }

    public func host(url: URL) -> ProductHost? {
        ProductHost.fromUrl(url, tld: tld)
    }

    public func host(navigationDestination: String) -> ProductHost? {
        ProductHost.parse(navigationDestination, tld: tld)
    }

    public func page(url: URL) -> ProductPage? {
        ProductPage.fromUrl(url, tld: tld)
    }

    public func page(navigationDestination: String) -> ProductPage? {
        ProductPage.fromNavigationDestination(navigationDestination, tld: tld)
    }

    public func host(label: String) -> ProductHost? {
        ProductHost(name: label, root: tld)
    }
}
