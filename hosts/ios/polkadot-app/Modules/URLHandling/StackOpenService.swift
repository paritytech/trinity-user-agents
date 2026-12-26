import Foundation

/// Hands `stack?url=<descriptor>&key=<key>` links to the import. The core decides whether the rest of the link reads.
final class StackOpenService: URLHandlingServiceProtocol {
    private let openStack: @MainActor (URL) -> Void

    init(openStack: @escaping @MainActor (URL) -> Void) {
        self.openStack = openStack
    }

    func handle(url: URL) -> Bool {
        guard url.host() == "stack" else {
            return false
        }

        Task { @MainActor [openStack] in openStack(url) }
        return true
    }
}
