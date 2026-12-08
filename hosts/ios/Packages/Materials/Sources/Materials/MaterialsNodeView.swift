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
/// image. While an image among the children is loading again, the layers keep the last Base and the snapshot waits.
public struct MaterialsNodeView: View {
    let index: Int
    let children: AnyView
    let childrenRevision: Int
    let childrenSettled: Bool
    let childrenLoading: Bool
    let face: MaterialsFace

    @State private var size: CGSize = .zero
    @State private var liveHost = LiveHost()
    @Environment(\.displayScale) private var displayScale
    @Environment(\.materialsVisible) private var isVisible

    public init(
        index: Int,
        children: AnyView,
        childrenRevision: Int,
        childrenSettled: Bool,
        childrenLoading: Bool,
        face: MaterialsFace
    ) {
        self.index = index
        self.children = children
        self.childrenRevision = childrenRevision
        self.childrenSettled = childrenSettled
        self.childrenLoading = childrenLoading
        self.face = face
    }

    public var body: some View {
        LiveChildren(
            children: children,
            isCovered: areLayersCoveringChildren,
            host: liveHost,
            onWindowChange: { [face, liveHost] isInWindow in
                if !isInWindow { face.baseScheduler.cancel(node: liveHost) }
            }
        )
        .onGeometryChange(for: CGSize.self) { $0.size } action: { size = $0 }
        .overlay { surface }
        .onChange(of: currentBaseKey, initial: true) { requestBase() }
        .onChange(of: isVisible) { _, isNowVisible in
            face.baseScheduler.setVisible(node: liveHost, isVisible: isNowVisible)
        }
        .onChange(of: childrenLoading) { _, isLoading in
            if isLoading {
                face.baseScheduler.cancel(node: liveHost)
            } else {
                requestBase()
            }
        }
        .onDisappear { face.baseScheduler.cancel(node: liveHost) }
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

/// Reports when it joins or leaves a window.
private final class WindowObservingView: UIView {
    var onWindowChange: ((Bool) -> Void)?

    override func didMoveToWindow() {
        super.didMoveToWindow()
        onWindowChange?(window != nil)
    }
}

/// Draws the children in a hosting controller, which is how a snapshot can draw them. The environment of the view
/// around it does not cross into that controller, so `updateUIView` passes it on.
private struct LiveChildren: UIViewRepresentable {
    let children: AnyView
    let isCovered: Bool
    let host: LiveHost
    let onWindowChange: (Bool) -> Void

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
        let container = WindowObservingView()
        container.onWindowChange = onWindowChange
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

    /// Queues this node's Base on the shared scheduler. A newer key replaces the queued closure in place, so a burst of
    /// changes takes one Base.
    func requestBase() {
        guard !childrenLoading else { return }
        face.baseScheduler.request(node: liveHost, isVisible: isVisible) { snapshotBase() }
    }

    /// Draws the live children into the Base. The scheduler calls it on a display frame, after Core Animation has
    /// committed this turn's changes.
    @MainActor
    func snapshotBase() {
        guard let renderer, size.width > 0, size.height > 0 else { return }
        // Out of every window the Base stays freed; the return to a window raises baseRequests and reruns this.
        guard renderer.baseRevision == 0 || renderer.isInWindow else { return }
        do {
            guard let view = liveHost.view else { throw MaterialStackRendererError.snapshotUnavailable }
            try renderer.setBase(snapshotOf: view, size: size, scale: displayScale)
        } catch {
            face.baseFailed(at: index, error: error)
        }
    }
}
