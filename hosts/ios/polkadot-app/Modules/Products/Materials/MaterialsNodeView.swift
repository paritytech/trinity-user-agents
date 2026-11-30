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

extension EnvironmentValues {
    /// False while the card's face is out of sight, which stops its Materials nodes drawing and pauses their clock.
    @Entry var materialsVisible = true
}

extension View {
    /// Stops this view's Materials drawing while it is scrolled out of its scroll view's visible bounds.
    func materialsHiddenWhenScrolledAway() -> some View {
        modifier(MaterialsScrollVisibility())
    }
}

private struct MaterialsScrollVisibility: ViewModifier {
    @State private var isOnScreen = true

    func body(content: Content) -> some View {
        content
            .onGeometryChange(for: Bool.self) { proxy in
                let visibleBounds = proxy.bounds(of: .scrollView)
                return visibleBounds?.intersects(CGRect(origin: .zero, size: proxy.size)) ?? true
            } action: { isOnScreen = $0 }
            .environment(\.materialsVisible, isOnScreen)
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
    @Environment(\.displayScale) private var displayScale
    @Environment(\.materialsVisible) private var isVisible

    var body: some View {
        children
            .opacity(isSurfaceDrawing ? 0 : 1)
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

    var isSurfaceDrawing: Bool {
        renderer != nil && baseKey == currentBaseKey
    }

    @ViewBuilder
    var surface: some View {
        if let renderer, isSurfaceDrawing {
            GPUSurface(
                renderable: renderer,
                context: face.gpuContext,
                systemState: .shared,
                isVisible: isVisible,
                onStats: { [index, face] stats in face.record(stats, at: index) },
                onPlain: { [index, face] in face.fallBackOverBudget(at: index) }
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
