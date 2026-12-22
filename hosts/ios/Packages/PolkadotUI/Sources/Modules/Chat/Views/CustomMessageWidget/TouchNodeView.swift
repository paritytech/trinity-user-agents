import SwiftUI
import UIKit.UIGestureRecognizerSubclass

/// A `Touch` node: its children, under a clear view that hands the finger to the core and sends the
/// actions it fires. A node that takes no touch draws its children alone, exactly as a box draws them.
struct TouchNodeView<Children: View>: View {
    let node: WidgetTouchNode
    @ViewBuilder let children: () -> Children

    @Environment(\.widgetTouchAreas) private var touchAreas
    @Environment(\.widgetActionHandler) private var actionHandler
    @State private var size: CGSize = .zero

    var body: some View {
        let area = touchArea
        children()
            .onGeometryChange(for: CGSize.self) { $0.size } action: { size = $0 }
            .onChange(of: size, initial: true) { makeArea() }
            .onChange(of: area == nil, initial: true) { makeArea() }
            .overlay {
                if let area {
                    TouchCaptureView(area: area, drag: node.drag) { actions in
                        actions.forEach { actionHandler?($0, nil) }
                    }
                }
            }
            .accessibilityActions {
                ForEach(area?.accessibilityActions ?? []) { action in
                    Button(action.name) {
                        area?.activate(action, time: CACurrentMediaTime()).forEach { actionHandler?($0, nil) }
                    }
                }
            }
    }

    private var takesTouchAtSize: Bool {
        node.takesTouch && size.width > 0 && size.height > 0
    }

    private var touchArea: (any WidgetTouchTracking)? {
        guard takesTouchAtSize else { return nil }
        return touchAreas?.area(node.index, size: size)
    }

    private func makeArea() {
        guard takesTouchAtSize else { return }
        _ = touchAreas?.makeArea(node.index, size: size)
    }
}

private struct TouchCaptureView: UIViewRepresentable {
    let area: any WidgetTouchTracking
    let drag: WidgetTouchNode.Drag
    let fire: ([String]) -> Void

    func makeUIView(context _: Context) -> UIView {
        let view = UIView()
        view.backgroundColor = .clear
        view.addGestureRecognizer(TouchRecognizer())
        return view
    }

    func updateUIView(_ view: UIView, context _: Context) {
        guard let recognizer = view.gestureRecognizers?.first as? TouchRecognizer else { return }
        recognizer.area = area
        recognizer.drag = drag
        recognizer.fire = fire
    }
}

/// Reports `down` as the finger lands, and begins or fails as `WidgetTouchNode.Drag.decision` says. A failure
/// reports `cancel`, so the chat scrolls.
private final class TouchRecognizer: UIGestureRecognizer {
    var area: (any WidgetTouchTracking)?
    var drag: WidgetTouchNode.Drag = .any
    var fire: ([String]) -> Void = { _ in }
    private var tracked: UITouch?
    private var start: CGPoint = .zero

    init() {
        super.init(target: nil, action: nil)
        cancelsTouchesInView = false
    }

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent) {
        super.touchesBegan(touches, with: event)
        guard tracked == nil, let touch = touches.first else { return }
        tracked = touch
        start = touch.location(in: view)
        report(.down, at: start)
        if drag.decision(movedBy: .zero) == .begin { state = .began }
    }

    override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent) {
        super.touchesMoved(touches, with: event)
        guard let tracked, touches.contains(tracked) else { return }
        let point = tracked.location(in: view)
        if state == .possible {
            switch decision(at: point) {
            case .undecided:
                break
            case .begin:
                state = .began
            case .fail:
                report(.cancel, at: point)
                state = .failed
                return
            }
        }
        report(.move, at: point)
        if state == .began || state == .changed { state = .changed }
    }

    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent) {
        super.touchesEnded(touches, with: event)
        guard let tracked, touches.contains(tracked) else { return }
        let point = tracked.location(in: view)
        // A quick flick can lift before any move is reported, and from the node's edge the core reads it as a tap.
        guard state != .possible || decision(at: point) != .fail else {
            report(.cancel, at: point)
            state = .failed
            return
        }
        report(.up, at: point)
        state = .ended
    }

    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent) {
        super.touchesCancelled(touches, with: event)
        guard let tracked, touches.contains(tracked) else { return }
        report(.cancel, at: tracked.location(in: view))
        state = state == .possible ? .failed : .cancelled
    }

    override func reset() {
        super.reset()
        tracked = nil
    }

    /// The chat scrolls only once this recognizer failed, so a drag it keeps never moves the list.
    override func shouldBeRequiredToFail(by other: UIGestureRecognizer) -> Bool {
        other.view is UIScrollView
    }

    private func decision(at point: CGPoint) -> WidgetDragDecision {
        drag.decision(movedBy: CGVector(dx: point.x - start.x, dy: point.y - start.y))
    }

    private func report(_ phase: WidgetTouchPhase, at point: CGPoint) {
        guard let area else { return }
        let actions = area.touch(phase, at: point, time: CACurrentMediaTime())
        if !actions.isEmpty { fire(actions) }
    }
}
