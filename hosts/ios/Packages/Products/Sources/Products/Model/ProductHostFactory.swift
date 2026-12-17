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
}

public final class ProductHostFactory: ProductHostProviding {
    private let stack: Stack

    public init(stack: Stack) {
        self.stack = stack
    }

    public func host(rawString: String) -> ProductHost? {
        ProductHost.parse(rawString, stack: stack)
    }

    public func host(url: URL) -> ProductHost? {
        ProductHost.fromUrl(url, stack: stack)
    }

    public func host(navigationDestination: String) -> ProductHost? {
        ProductHost.parse(navigationDestination, stack: stack)
    }

    public func page(url: URL) -> ProductPage? {
        ProductPage.fromUrl(url, stack: stack)
    }

    public func page(navigationDestination: String) -> ProductPage? {
        ProductPage.fromNavigationDestination(navigationDestination, stack: stack)
    }

    public func host(label: String) -> ProductHost? {
        ProductHost(name: label, stack: stack)
    }
}
