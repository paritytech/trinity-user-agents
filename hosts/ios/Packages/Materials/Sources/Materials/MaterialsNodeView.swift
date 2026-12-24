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

/// What a Materials node's children look like now. Until every image among them has loaded once they are `loading`
/// and the node draws Plain. `reloading` means an image among the live children is loading again; the layers keep the
/// last Base and no new one is taken. `settled` carries a revision that changes whenever their pictures change, and
/// each new revision takes a new Base.
public enum MaterialsChildrenState: Equatable, Sendable {
    case loading
    case reloading
    case settled(revision: Int)
}

/// One Materials node. Its children draw live in a hosting view, and while its layers are ready, the layers draw over
/// a snapshot of that view. A new snapshot is taken whenever the children's pictures change, which `childrenState`
/// carries as the revision of `settled`. Layers wait until every image among the children has loaded once, while
/// `loading`, so the snapshot shows every image. While an image among the children is `reloading`, the layers keep the
/// last Base and the snapshot waits. The layers draw `bleed` points past the node on every side, over a Base that holds
/// the children with that margin clear around them. `liftSurface` places the surface of a node that bleeds somewhere no
/// view around the node clips, given the node and the surface.
public struct MaterialsNodeView: View {
    public typealias LiftSurface = @MainActor (_ node: AnyView, _ surface: AnyView) -> AnyView

    let index: Int
    let bleed: CGFloat
    let liftSurface: LiftSurface?
    let children: AnyView
    let childrenState: MaterialsChildrenState
    let face: MaterialsFace

    @State private var size: CGSize = .zero
    @State private var liveHost = LiveHost()
    @State private var windowGeneration = 0
    @State private var isInHiddenCell = false
    @Environment(\.displayScale) private var displayScale
    @Environment(\.materialsVisible) private var isVisible

    public init(
        index: Int,
        bleed: CGFloat = 0,
        liftSurface: LiftSurface? = nil,
        children: AnyView,
        childrenState: MaterialsChildrenState,
        face: MaterialsFace
    ) {
        self.index = index
        self.bleed = bleed
        self.liftSurface = liftSurface
        self.children = children
        self.childrenState = childrenState
        self.face = face
    }

    public var body: some View {
        placingSurface(over: LiveChildren(
            children: children,
            isCovered: areLayersCoveringChildren,
            host: liveHost,
            onWindowChange: { [face, liveHost] isInWindow in
                if isInWindow {
                    windowGeneration += 1
                } else {
                    face.baseScheduler.cancel(node: liveHost)
                }
            }
        )
        .onGeometryChange(for: CGSize.self) { $0.size } action: { size = $0 })
            .onChange(of: currentBaseKey, initial: true) { updateBaseRequest() }
            .onChange(of: touchBinding, initial: true) { bindTouch() }
            .onChange(of: touchArea?.revision) { renderer?.markTouchChanged() }
            .onChange(of: windowGeneration) { updateBaseRequest() }
            .onChange(of: isVisible) { _, isNowVisible in
                face.baseScheduler.setVisible(node: liveHost, isVisible: isNowVisible)
            }
            .onAppear {
                isInHiddenCell = false
                liveHost.show(face)
                // Leaving the screen cancelled a waiting request, and a kept renderer brings no new key to ask again.
                updateBaseRequest()
            }
            .onChange(of: ObjectIdentifier(face)) {
                // A reused chat cell keeps this view and gives it another message's face.
                guard liveHost.isShowing else { return }
                liveHost.show(face)
            }
            .onDisappear {
                face.baseScheduler.cancel(node: liveHost)
                isInHiddenCell = liveHost.view?.window != nil
                liveHost.hide()
            }
    }
}

/// Where a node's surface draws: over the node, over the node grown by its bleed, or wherever the lift puts it.
enum MaterialsSurfacePlacement: Equatable {
    case overNode
    case grown(by: CGFloat)
    case lifted

    init(bleed: CGFloat, canLift: Bool) {
        if bleed <= 0 {
            self = .overNode
        } else {
            self = canLift ? .lifted : .grown(by: bleed)
        }
    }
}

/// The renderer and the touch area it reads. Either changing binds them again.
private struct TouchBinding: Equatable {
    let renderer: ObjectIdentifier?
    let touchArea: ObjectIdentifier?
}

/// What a Base was snapshotted for. A new tree, new children pictures, size or renderer takes a new one.
struct BaseKey: Equatable {
    let treeRevision: Int
    let childrenState: MaterialsChildrenState
    let size: CGSize
    let renderer: ObjectIdentifier?
}

/// Holds the hosted children's view, so the snapshot can draw it, and the face's pixels while the node is on screen.
@MainActor
private final class LiveHost {
    weak var view: UIView?
    private var pixelHold: MaterialsPixelHold?

    var isShowing: Bool { pixelHold != nil }

    func show(_ face: MaterialsFace) {
        hide()
        let hold = face.holdPixels()
        MaterialsRecentPixels.shared.forget(hold)
        pixelHold = hold
    }

    func hide() {
        guard let pixelHold else { return }
        MaterialsRecentPixels.shared.keep(pixelHold)
        self.pixelHold = nil
    }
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
        (container as? WindowObservingView)?.onWindowChange = onWindowChange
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
        face.renderer(at: index, childrenSettled: childrenState != .loading)
    }

    var currentBaseKey: BaseKey {
        BaseKey(
            treeRevision: face.treeRevision,
            childrenState: childrenState,
            size: size,
            renderer: renderer.map(ObjectIdentifier.init)
        )
    }

    @ViewBuilder
    func placingSurface(over node: some View) -> some View {
        switch MaterialsSurfacePlacement(bleed: bleed, canLift: liftSurface != nil) {
        case .overNode:
            node.overlay { surface }
        case let .grown(margin):
            node.overlay { surface.padding(-margin) }
        case .lifted:
            liftSurface?(AnyView(node), AnyView(surface))
        }
    }

    var touchArea: MaterialsTouchArea? {
        face.touchArea(forNode: index)
    }

    var touchBinding: TouchBinding {
        TouchBinding(renderer: renderer.map(ObjectIdentifier.init), touchArea: touchArea.map(ObjectIdentifier.init))
    }

    func bindTouch() {
        renderer?.touch = touchArea?.native
        renderer?.markTouchChanged()
    }

    /// Stays mounted once a Base exists, because the surface is what notices the window coming back. A list keeps the
    /// cells it scrolled away in the window, so a node in one drops its surface, or it would go on drawing.
    var isSurfaceMounted: Bool {
        !isInHiddenCell && (renderer?.baseRevision ?? 0) > 0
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
                contentRevision: renderer.drawRevision,
                onStats: { [index, face] stats in face.record(stats, at: index) },
                onPlain: { [index, face] in face.fallBackOverBudget(at: index) }
            )
            .allowsHitTesting(false)
            .accessibilityHidden(true)
        }
    }

    /// Queues this node's Base on the shared scheduler while its children are settled, and cancels a queued one
    /// otherwise, so the layers keep the last Base. A newer key replaces the queued taker in place, so a burst of
    /// changes takes one Base. A renderer that already holds a Base taken for this key needs none, so a node that
    /// appears again takes no snapshot.
    func updateBaseRequest() {
        guard case .settled = childrenState, renderer?.baseKey != currentBaseKey else {
            face.baseScheduler.cancel(node: liveHost)
            return
        }
        face.baseScheduler.request(node: liveHost, isVisible: isVisible, taker: self)
    }

    /// Draws the live children into the Base. The scheduler calls it on the second display frame after the request,
    /// once the turn that settled the children has committed.
    @MainActor
    func snapshotBase() {
        guard let renderer, size.width > 0, size.height > 0 else { return }
        // Out of every window the kept Base stays; a snapshot there would draw nothing.
        guard renderer.baseRevision == 0 || renderer.isInWindow else { return }
        do {
            guard let view = liveHost.view else { throw MaterialStackRendererError.snapshotUnavailable }
            try renderer.setBase(snapshotOf: view, size: size, bleed: bleed, scale: displayScale)
            renderer.baseKey = currentBaseKey
        } catch {
            face.baseFailed(at: index, error: error)
        }
    }
}

extension MaterialsNodeView: MaterialsBaseTaker {
    func takeBase() {
        snapshotBase()
    }
}
