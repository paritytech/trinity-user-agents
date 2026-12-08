import GPURendering
import SwiftUI
import UIKit

public extension EnvironmentValues {
    /// False while the card's face is out of sight, which stops its Materials nodes drawing; their time starts at zero
    /// when it is back.
    @Entry var materialsVisible = true
}

public extension View {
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

/// One Materials node. Its children draw live in a hosting view, and while its layers are ready, the layers draw over
/// a snapshot of that view. A new snapshot is taken whenever the children's pictures change, which `childrenRevision`
/// counts. Layers wait until no image among the children is loading, `childrenSettled`, so the snapshot shows every
/// image.
public struct MaterialsNodeView: View {
    let index: Int
    let children: AnyView
    let childrenRevision: Int
    let childrenSettled: Bool
    let face: MaterialsFace

    @State private var size: CGSize = .zero
    @State private var liveHost = LiveHost()
    @Environment(\.displayScale) private var displayScale
    @Environment(\.materialsVisible) private var isVisible

    public init(index: Int, children: AnyView, childrenRevision: Int, childrenSettled: Bool, face: MaterialsFace) {
        self.index = index
        self.children = children
        self.childrenRevision = childrenRevision
        self.childrenSettled = childrenSettled
        self.face = face
    }

    public var body: some View {
        LiveChildren(children: children, isCovered: areLayersCoveringChildren, host: liveHost)
            .onGeometryChange(for: CGSize.self) { $0.size } action: { size = $0 }
            .overlay { surface }
            .task(id: currentBaseKey) { await snapshotBase() }
    }
}

/// What a Base was snapshotted for. A new tree, new children pictures, size or renderer takes a new one.
private struct BaseKey: Equatable {
    let treeRevision: Int
    let childrenRevision: Int
    let size: CGSize
    let renderer: ObjectIdentifier?
    let baseRequests: Int
}

/// Holds the hosted children's view, so the snapshot can draw it.
private final class LiveHost {
    weak var view: UIView?
}

/// Resumes on the next display frame, once Core Animation has committed this turn's changes.
@MainActor
private func nextDisplayFrame() async {
    await withCheckedContinuation { continuation in
        OneShotDisplayLink.start { continuation.resume() }
    }
}

/// Calls its closure once, on the next display frame. The display link retains this target until it is invalidated.
private final class OneShotDisplayLink: NSObject {
    private let onFrame: () -> Void

    private init(onFrame: @escaping () -> Void) {
        self.onFrame = onFrame
    }

    static func start(_ onFrame: @escaping () -> Void) {
        let oneShot = OneShotDisplayLink(onFrame: onFrame)
        let link = CADisplayLink(target: oneShot, selector: #selector(fire(_:)))
        link.add(to: .main, forMode: .common)
    }

    @objc private func fire(_ link: CADisplayLink) {
        link.invalidate()
        onFrame()
    }
}

/// Draws the children in a hosting controller, which is how a snapshot can draw them. The environment of the view
/// around it does not cross into that controller, so `updateUIView` passes it on.
private struct LiveChildren: UIViewRepresentable {
    let children: AnyView
    let isCovered: Bool
    let host: LiveHost

    final class Coordinator {
        let hostingController = UIHostingController<AnyView>(rootView: AnyView(EmptyView()))

        init() {
            hostingController.sizingOptions = [.intrinsicContentSize]
            hostingController.safeAreaRegions = []
            hostingController.view.backgroundColor = .clear
        }
    }

    func makeCoordinator() -> Coordinator {
        Coordinator()
    }

    func makeUIView(context: Context) -> UIView {
        let hostedView: UIView = context.coordinator.hostingController.view
        hostedView.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        let container = UIView()
        container.addSubview(hostedView)
        host.view = hostedView
        return container
    }

    func updateUIView(_ container: UIView, context: Context) {
        context.coordinator.hostingController.rootView = AnyView(children.environment(\.self, context.environment))
        // A mask hides the covered children on screen. Hit testing ignores layer masks, so their buttons still take
        // touches, and the snapshot draws the hosted view itself, so the Base keeps them.
        let isMasked = container.layer.mask != nil
        if isCovered != isMasked {
            container.layer.mask = isCovered ? CALayer() : nil
        }
    }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView _: UIView, context: Context) -> CGSize? {
        context.coordinator.hostingController.sizeThatFits(
            in: CGSize(width: proposal.width ?? .infinity, height: proposal.height ?? .infinity)
        )
    }
}

private extension MaterialsNodeView {
    var renderer: MaterialStackRenderer? {
        face.renderer(at: index, childrenSettled: childrenSettled)
    }

    var currentBaseKey: BaseKey {
        let renderer = renderer
        return BaseKey(
            treeRevision: face.treeRevision,
            childrenRevision: childrenRevision,
            size: size,
            renderer: renderer.map(ObjectIdentifier.init),
            baseRequests: renderer?.baseRequests ?? 0
        )
    }

    /// Stays mounted after its Base is released, because the surface is what notices the window coming back.
    var isSurfaceMounted: Bool {
        (renderer?.baseRevision ?? 0) > 0
    }

    var areLayersCoveringChildren: Bool {
        renderer?.hasDrawnBase == true
    }

    @ViewBuilder
    var surface: some View {
        if let renderer, isSurfaceMounted {
            GPUSurface(
                renderable: renderer,
                context: face.gpuContext,
                systemState: .shared,
                isVisible: isVisible,
                contentRevision: renderer.baseRevision,
                onStats: { [index, face] stats in face.record(stats, at: index) },
                onPlain: { [index, face] in face.fallBackOverBudget(at: index) }
            )
            .allowsHitTesting(false)
            .accessibilityHidden(true)
        }
    }

    /// Draws the live children into the Base once the next display frame has committed them. A newer key cancels this
    /// task, so a burst of changes in one frame takes one Base.
    @MainActor
    func snapshotBase() async {
        guard let renderer, size.width > 0, size.height > 0 else { return }
        // Out of every window the Base stays freed; the return to a window raises baseRequests and reruns this.
        guard renderer.baseRevision == 0 || renderer.isInWindow else { return }
        await nextDisplayFrame()
        guard !Task.isCancelled else { return }
        do {
            guard let view = liveHost.view else { throw MaterialStackRendererError.snapshotUnavailable }
            try renderer.setBase(snapshotOf: view, size: size, scale: displayScale)
        } catch {
            face.baseFailed(at: index, error: error)
        }
    }
}
