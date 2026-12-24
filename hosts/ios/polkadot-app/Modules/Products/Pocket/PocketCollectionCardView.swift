import Materials
import PolkadotUI
import Products
import SwiftUI

/// One card as the collection draws it: the face the host holds, replaced by
/// every face its product draws while the card is on screen.
struct PocketCollectionCardView: View {
    let card: PocketCardViewModel
    let pocket: ProductPocketService?

    init(card: PocketCardViewModel, pocket: ProductPocketService? = nil) {
        self.card = card
        self.pocket = pocket ?? .current
    }

    @State private var streamed: CustomMessageWidgetNode?
    @State private var materialsFace: MaterialsFace?
    /// Coming back to the Pocket tab would otherwise show the card Plain until its Materials loaded again.
    @State private var materialsPixels: MaterialsPixelHold?

    var body: some View {
        PocketProductCardView(
            title: card.title,
            face: streamed ?? card.face,
            resolveImage: pocket?.images(of: card.key.productId).map { [privileged = card.privileged] images in
                WidgetImageResolver.cached { source in
                    if privileged, case let .archive(path) = source,
                       let shipped = AssetPinnedPocketCards.image(at: path) {
                        return shipped
                    }
                    return await images.resolve(source)
                }
            },
            onAction: { action, value in send(action, value) },
            materialsDrawer: materialsFace?.drawer
        )
        // Keyed on the Pocket as well as the card: a session that installed a
        // new one ended the stream this card was drawing, and a key of its own
        // id alone would never start another.
        .task(id: DrawingKey(cardId: card.id, installation: pocket?.installation ?? 0)) { await draw() }
        .onChange(of: card.tree) { _, tree in
            guard streamed == nil, let tree else { return }
            materialsFace?.show(tree)
        }
    }

    /// What a card's drawing task is keyed on: the card, and the Pocket it is
    /// being drawn from.
    private struct DrawingKey: Equatable {
        let cardId: String
        let installation: Int
    }

    private func draw() async {
        var bundledImage: (@Sendable (String) -> URL?)?
        if card.privileged { bundledImage = { AssetPinnedPocketCards.image(at: $0) } }
        materialsFace = pocket?.materialsFaces.face(for: card.key) {
            pocket?.materialsFaceFactory?.face(
                context: .pocketCard(cardId: card.key.cardId.value),
                images: pocket?.images(of: card.key.productId),
                bundledImage: bundledImage
            )
        }
        materialsPixels = materialsFace?.holdPixels()
        // The row and the opened card share one face. One that already draws the card keeps its tree, because the
        // collection's face can be older and a tree without Materials drops the face's renderers.
        if let shownTree = materialsFace?.shownTree {
            streamed = shownTree.toWidgetNode()
        } else if let tree = card.tree {
            materialsFace?.show(tree)
        }
        guard let pocket else { return }

        for await face in pocket.faces(for: card.key) {
            streamed = face.toWidgetNode()
            materialsFace?.show(face)
        }
    }

    /// A press carries no payload; a text edit carries the new value as UTF-8,
    /// which is the shape every host sends.
    private func send(_ action: String, _ value: String?) {
        pocket?.send(action: action, payload: Data((value ?? "").utf8), for: card.key)
    }
}
