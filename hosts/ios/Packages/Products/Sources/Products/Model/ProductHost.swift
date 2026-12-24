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

extension Stack {
    func productHost(rawString: String) -> ProductHost? {
        parseProductLink(input: rawString).map { ProductHost(link: $0) }
    }

    func productHost(url: URL) -> ProductHost? {
        productHost(rawString: url.absoluteString)
    }
}
