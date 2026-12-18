import Foundation
import Products

/// Scripted `ProductHostProviding`: a fixed answer for `host(label:)`.
final class StubProductHostProvider: ProductHostProviding, @unchecked Sendable {
    let labelHost: ProductHost?

    private(set) var lastLabel: String?

    init(labelHost: ProductHost?) {
        self.labelHost = labelHost
    }

    func host(rawString _: String) -> ProductHost? {
        nil
    }

    func host(url _: URL) -> ProductHost? {
        nil
    }

    func host(navigationDestination _: String) -> ProductHost? {
        nil
    }

    func page(url _: URL) -> ProductPage? {
        nil
    }

    func page(navigationDestination _: String) -> ProductPage? {
        nil
    }

    func host(label: String) -> ProductHost? {
        lastLabel = label
        return labelHost
    }

    func shareURL(for _: ProductHost) -> URL? {
        nil
    }
}
