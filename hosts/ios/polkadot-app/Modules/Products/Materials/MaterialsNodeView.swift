import DesignSystem
import GPURendering
import PolkadotUI
import SwiftUI

extension MaterialsFace {
    /// Draws this face's Materials nodes for the widget view.
    var drawer: WidgetMaterialsDrawer {
        WidgetMaterialsDrawer { [weak self] index, children, imagesLoaded in
            guard let self else { return children }
            return AnyView(
                MaterialsNodeView(index: index, children: children, childImagesLoaded: imagesLoaded, face: self)
            )
        }
    }
}

/// One Materials node: its children, and while its layers are ready, the layers drawn over a snapshot of them.
/// Nothing is snapshotted until every image among the children has loaded or failed, which is when the children
/// draw them all on their first draw, the one a snapshot takes.
struct MaterialsNodeView: View {
    let index: Int
    let children: AnyView
    let childImagesLoaded: Bool
    let face: MaterialsFace

    @State private var size: CGSize = .zero
    @State private var baseKey: BaseKey?
    @State private var isOverBudget = false
    @Environment(\.displayScale) private var displayScale

    var body: some View {
        children
            .onGeometryChange(for: CGSize.self) { $0.size } action: { size = $0 }
            .overlay { surface }
            .task(id: currentBaseKey) { snapshotBase() }
    }
}

/// What a Base was snapshotted for. A new tree, size or renderer takes a new one.
private struct BaseKey: Equatable {
    let treeRevision: Int
    let size: CGSize
    let renderer: ObjectIdentifier?
}

private extension MaterialsNodeView {
    var renderer: MaterialStackRenderer? {
        face.renderer(at: index, childImagesLoaded: childImagesLoaded)
    }

    var currentBaseKey: BaseKey {
        BaseKey(treeRevision: face.treeRevision, size: size, renderer: renderer.map(ObjectIdentifier.init))
    }

    @ViewBuilder
    var surface: some View {
        if let renderer, !isOverBudget, baseKey == currentBaseKey {
            GPUSurface(
                renderable: renderer,
                context: face.gpuContext,
                systemState: .shared,
                onStats: { [index, face] stats in face.record(stats, at: index) },
                onPlain: { isOverBudget = true }
            )
            .allowsHitTesting(false)
            .accessibilityHidden(true)
        }
    }

    /// The Base is the children as the card draws them, so it carries the environment the card gives them.
    func snapshotBase() {
        let key = currentBaseKey
        guard let renderer, size.width > 0, size.height > 0 else {
            baseKey = nil
            return
        }
        let snapshot = ImageRenderer(
            content: children
                .frame(width: size.width, height: size.height)
                .environment(\.appTheme, .berlinNight)
                .environment(\.colorScheme, .dark)
        )
        snapshot.scale = displayScale
        guard let image = snapshot.cgImage else {
            baseKey = nil
            return
        }
        do {
            try renderer.setBase(image)
            baseKey = key
        } catch {
            baseKey = nil
        }
    }
}
