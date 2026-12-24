import FoundationExt
import Materials

/// The Materials face of each Pocket card on display, shared by every view that draws the card, so opening a card
/// reuses the face its Pocket row already resolved. A face lives only while a view holds it.
@MainActor
final class PocketMaterialsFaceCache {
    private var faces: [PocketCardKey: WeakBox<MaterialsFace>] = [:]

    func face(for key: PocketCardKey, make: () -> MaterialsFace?) -> MaterialsFace? {
        if let face = faces[key]?.value { return face }
        let made = make()
        faces = faces.filter { $0.value.value != nil }
        faces[key] = made.map(WeakBox.init)
        return made
    }
}
