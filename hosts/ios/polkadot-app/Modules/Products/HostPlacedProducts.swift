import Foundation
import Keystore_iOS
import Products
import TrUAPIHost

/// The products the host itself puts in chat: present on first run, with no add, install or discover
/// step, and removable by nobody. The chat analogue of Pocket's privileged card
/// (`docs/rfcs/pocket-modality.md`). The core decides which they are.
enum HostPlacedProducts {
    /// Whether the host places these is ``SettingsManagerProtocol/isHostPlacementEnabled``.
    static func all(tld: String) throws -> [HostPlacedChat] {
        try hostPlacedChats(networkSuffix: tld)
    }

    /// An exact match under the stack's TLD, so `app.dim2.dot` is a different publisher and is not
    /// host-placed, and neither is `dim2.dot` on a `paseo` stack.
    static func contains(
        productId: ProductId,
        tldProvider: DotNsTldProviding = DotNsTldProviderFacade.shared
    ) -> Bool {
        guard let tld = tldProvider.currentTld() else {
            return false
        }

        return (try? all(tld: tld))?.contains { $0.productId == productId } ?? false
    }
}

protocol HostPlacedProductsProviding: Sendable {
    func placedProductIds() async -> [ProductId]
}

final class HostPlacedProductsProvider: HostPlacedProductsProviding, @unchecked Sendable {
    private let settingsManager: SettingsManagerProtocol
    private let tldProvider: DotNsTldProviding

    init(settingsManager: SettingsManagerProtocol, tldProvider: DotNsTldProviding) {
        self.settingsManager = settingsManager
        self.tldProvider = tldProvider
    }

    func placedProductIds() async -> [ProductId] {
        guard settingsManager.isHostPlacementEnabled,
              let tld = tldProvider.currentTld() else {
            return []
        }

        return (try? HostPlacedProducts.all(tld: tld))?.map(\.productId) ?? []
    }
}
