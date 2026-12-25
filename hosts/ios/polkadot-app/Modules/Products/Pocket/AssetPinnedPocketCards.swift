import Foundation
import Products
import TrUAPIHost

/// The cards the stack pins, each drawn from a face bundled with the app until
/// its product streams its own.
///
/// Keep in step with Humanity: `Faces/` is an exact copy of `blueprint.json`
/// (here `pocket-humanity.json`) and the `blueprint-*` images in
/// `apps/humanity-worker/public/pocket/` of paritytech/individuality-apps, the
/// face its worker draws until the card is ready, so the card does not change
/// when the worker takes over. Copy them again when they change there, into the
/// Android app's `assets/pocket/` too.
///
/// The wordmark scales with the card, so it moves a little when the real card
/// appears. Humanity can draw it at its real size, and this copy with it, once
/// Android cuts off an image wider than its card:
/// https://github.com/paritytech/trinity-user-agents/issues/2827
struct AssetPinnedPocketCards: PinnedPocketCards {
    private let stack: Stack?

    init(stack: Stack? = TrUAPIBundledStack.opened) {
        self.stack = stack
    }

    func pinned(_ key: PocketCardKey) -> PocketCardEntry? {
        PrivilegedProducts.pinnedCards(stack: stack)
            .first { $0.productId == key.productId && $0.cardId == key.cardId.value }
            .map { PocketCardEntry(key: key, title: $0.title, privileged: true) }
    }

    /// The face shipped with the app, shown until the backing product draws its
    /// own. Bundled, so a failure here is a build defect, not product input.
    func face(for cardId: PocketCardId) async -> RendererNode? {
        guard let url = Bundle.main.url(forResource: "pocket-\(cardId.value)", withExtension: "json"),
              let json = try? String(contentsOf: url, encoding: .utf8)
        else {
            return nil
        }

        return try? parseRendererNodeJson(json: json)
    }

    /// The app's own copy of an image a pinned card's face names, so it needs
    /// no archive. Every `/` becomes `-`, so the lookup stays at the bundle root.
    ///
    /// shortcut: the app's copy shadows the product's file at the same path
    /// until the next app release.
    nonisolated static func image(at path: String) -> URL? {
        guard path.hasPrefix("pocket/") else { return nil }

        return Bundle.main.url(forResource: path.replacingOccurrences(of: "/", with: "-"), withExtension: nil)
    }
}
