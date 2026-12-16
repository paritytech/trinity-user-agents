import Foundation
import TrUAPIHost

/// The products the host itself puts in chat: present on first run, with no add, install or discover
/// step, and removable by nobody. The chat analogue of Pocket's privileged card
/// (`docs/rfcs/pocket-modality.md`). The core decides which they are.
enum HostPlacedProducts {
    /// Whether the host places these is ``SettingsManagerProtocol/isHostPlacementEnabled``.
    static func all(stack: Stack?) -> [HostPlacedChat] {
        PrivilegedProducts.chats(stack: stack)
    }

    /// An exact match, not a prefix test, so `app.dim2.dot` is a different publisher and is not
    /// host-placed.
    static func contains(productId: ProductId, stack: Stack? = TrUAPIBundledStack.opened) -> Bool {
        all(stack: stack).contains { $0.productId == productId }
    }
}
