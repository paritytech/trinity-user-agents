import Foundation
import Products
import TrUAPIHost

struct HostPlacedChat: Equatable, Sendable {
    let productId: ProductId
    let roomId: String
    let name: String
}

struct PinnedPocketCard: Equatable, Sendable {
    let productId: ProductId
    let cardId: String
    let title: String
}

/// The products the core names as part of the host, read by what the host uses each for.
enum PrivilegedProducts {
    struct RefreshTarget: Equatable, Sendable {
        let productId: ProductId
        let kinds: Set<ExecutableKind>
    }

    static func chats(tld: String) throws -> [HostPlacedChat] {
        try privilegedProducts(networkSuffix: tld).flatMap { entry in
            entry.usages.compactMap { usage -> HostPlacedChat? in
                guard case let .chat(chat) = usage else { return nil }

                return HostPlacedChat(productId: entry.productId, roomId: chat.roomId, name: chat.name)
            }
        }
    }

    static func pinnedCards(tld: String) throws -> [PinnedPocketCard] {
        try privilegedProducts(networkSuffix: tld).flatMap { entry in
            entry.usages.compactMap { usage -> PinnedPocketCard? in
                guard case let .pocket(card) = usage else { return nil }

                return PinnedPocketCard(productId: entry.productId, cardId: card.cardId, title: card.title)
            }
        }
    }

    static func collectibles(tld: String) throws -> ProductId? {
        try privilegedProducts(networkSuffix: tld).first { $0.usages.contains(.collectibles) }?.productId
    }

    static func refreshTargets(tld: String) throws -> [RefreshTarget] {
        try privilegedProducts(networkSuffix: tld).map { entry in
            RefreshTarget(productId: entry.productId, kinds: executableKinds(for: entry.usages))
        }
    }

    /// The app archive is kept for every privileged product; a chat and a card run in the worker,
    /// and an opened card is a widget page.
    static func executableKinds(for usages: [PrivilegedProductUsage]) -> Set<ExecutableKind> {
        usages.reduce(into: [.app]) { kinds, usage in
            switch usage {
            case .chat:
                kinds.insert(.worker)
            case .pocket:
                kinds.formUnion([.worker, .widget])
            case .collectibles:
                break
            }
        }
    }
}

protocol PrivilegedProductsProviding: Sendable {
    func refreshTargets() async throws -> [PrivilegedProducts.RefreshTarget]
}

final class PrivilegedProductsProvider: PrivilegedProductsProviding {
    private let tldProvider: DotNsTldProviding

    init(tldProvider: DotNsTldProviding) {
        self.tldProvider = tldProvider
    }

    func refreshTargets() async throws -> [PrivilegedProducts.RefreshTarget] {
        try await PrivilegedProducts.refreshTargets(tld: tldProvider.currentTldElseResolve())
    }
}
