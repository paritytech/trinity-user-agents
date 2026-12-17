import Foundation
import TrUAPIHost

public struct ProductHost: Sendable {
    private let identifier: ProductId

    public var name: String {
        productIdName(productId: identifier)!
    }

    init?(name: String, stack: Stack) {
        guard let identifier = try? stack.productIdFromName(name: name) else { return nil }
        self.identifier = identifier
    }

    init(link: ProductLink) {
        identifier = link.identifier
    }

    public func toDotDomain() -> ProductId {
        identifier
    }

    public func toShareDomain() -> String {
        productIdShareHost(productId: identifier)!
    }
}

extension ProductHost {
    static func parse(_ rawString: String, stack: Stack) -> ProductHost? {
        stack.parseProductLink(input: rawString).map { ProductHost(link: $0) }
    }

    static func fromUrl(_ url: URL, stack: Stack) -> ProductHost? {
        parse(url.absoluteString, stack: stack)
    }
}
