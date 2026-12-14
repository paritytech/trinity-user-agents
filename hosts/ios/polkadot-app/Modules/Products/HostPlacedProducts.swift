import Foundation
import TrUAPIHost

/// The products the host itself puts in chat: present on first run, with no add, install or discover
/// step, and removable by nobody. The chat analogue of Pocket's privileged card
/// (`docs/rfcs/pocket-modality.md`). The core decides which they are.
enum HostPlacedProducts {
    /// Whether the host places these is ``SettingsManagerProtocol/isHostPlacementEnabled``.
    static func all(tld: String) throws -> [HostPlacedChat] {
        try PrivilegedProducts.chats(tld: tld)
    }

    /// Read against the candidate's own TLD, so it answers without the chain read that listing
    /// needs — the trick Pocket's `pinned(key:)` uses. An exact match, not a prefix test, so
    /// `app.dim2.dot` is a different publisher and is not host-placed.
    static func contains(productId: ProductId) -> Bool {
        let labels = productId.rawValue.split(separator: ".")
        guard labels.count > 1, let tld = labels.last else {
            return false
        }

        return (try? all(tld: String(tld)))?.contains { $0.productId == productId } ?? false
    }
}
