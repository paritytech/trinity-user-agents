import Foundation
import TrUAPIHost

public protocol ProductHostProviding: Sendable {
    /// Parses an already-suffixed host string.
    func host(rawString: String) -> ProductHost?
    func host(url: URL) -> ProductHost?
    func host(navigationDestination: String) -> ProductHost?
    func page(url: URL) -> ProductPage?
    func page(navigationDestination: String) -> ProductPage?

    /// Builds the host for a bare label ("browse") under the stack's TLD.
    func host(label: String) -> ProductHost?

    /// The link that shares `host` on the stack's web gateway. Nil when `Stack.productShareUrl` gives none, such as
    /// for a development product and on a stack that names no gateway.
    func shareURL(for host: ProductHost) -> URL?
}

public final class ProductHostFactory: ProductHostProviding {
    private let stack: Stack

    public init(stack: Stack) {
        self.stack = stack
    }

    public func host(rawString: String) -> ProductHost? {
        stack.productHost(rawString: rawString)
    }

    public func host(url: URL) -> ProductHost? {
        stack.productHost(url: url)
    }

    public func host(navigationDestination: String) -> ProductHost? {
        stack.productHost(rawString: navigationDestination)
    }

    public func page(url: URL) -> ProductPage? {
        stack.productPage(url: url)
    }

    public func page(navigationDestination: String) -> ProductPage? {
        stack.productPage(navigationDestination: navigationDestination)
    }

    public func host(label: String) -> ProductHost? {
        ProductHost(name: label, stack: stack)
    }

    public func shareURL(for host: ProductHost) -> URL? {
        stack.productShareUrl(productId: host.toDotDomain()).flatMap(URL.init(string:))
    }
}
