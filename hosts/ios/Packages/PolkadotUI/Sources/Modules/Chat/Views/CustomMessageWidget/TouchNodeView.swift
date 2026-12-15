import SwiftUI
import UIKit.UIGestureRecognizerSubclass

/// A `Touch` node: its children, under a clear view that hands the finger to the core and sends the
/// actions it fires. A node that takes no touch draws its children alone, exactly as a box draws them.
struct TouchNodeView<Children: View>: View {
    let node: WidgetTouchNode
    @ViewBuilder let children: () -> Children

    @Environment(\.widgetTouchAreas) private var touchAreas
    @Environment(\.widgetActionHandler) private var actionHandler
    /// Inside a gesture that reports where the finger is, the gesture takes the finger and hands it on.
    @Environment(\.gestureFinger) private var finger
    @State private var size: CGSize = .zero
    @State private var follower = TouchFeedFollower()

    var body: some View {
        let area = touchArea
        children()
            .onGeometryChange(for: CGSize.self) { $0.size } action: { size = $0 }
            .onGeometryChange(for: CGPoint.self) { $0.frame(in: .global).origin } action: { follower.origin = $0 }
            .onChange(of: area.map { ObjectIdentifier($0) }, initial: true) { follow(area) }
            .onDisappear { finger?.unfollow(follower) }
            .overlay {
                if let area, finger == nil {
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

    private var touchArea: (any WidgetTouchTracking)? {
        guard node.takesTouch, size.width > 0, size.height > 0 else { return nil }
        return touchAreas?(node.index, size: size)
    }

    private func follow(_ area: (any WidgetTouchTracking)?) {
        guard let feed = finger else { return }
        guard let area else {
            feed.unfollow(follower)
            return
        }
        let handler = actionHandler
        follower.follow(feed, into: area) { actions in actions.forEach { handler?($0, nil) } }
    }
}

/// Where a `Touch` node sits on screen, read when a sample arrives.
@MainActor
final class TouchFeedFollower {
    var origin: CGPoint = .zero

    /// Takes the samples of `feed`, moved from the screen into this node's frame, and fires what `area` returns.
    ///
    /// `area` is held, because the touch areas a card hands out are made on each call and nothing else keeps them.
    func follow(_ feed: GestureFingerFeed, into area: any WidgetTouchTracking, fire: @escaping ([String]) -> Void) {
        feed.follow(self) { [self] phase, point in
            let local = CGPoint(x: point.x - origin.x, y: point.y - origin.y)
            fire(area.touch(phase, at: local, time: CACurrentMediaTime()))
        }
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
            switch drag.decision(movedBy: CGVector(dx: point.x - start.x, dy: point.y - start.y)) {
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
        report(.up, at: tracked.location(in: view))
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

    private func report(_ phase: WidgetTouchPhase, at point: CGPoint) {
        guard let area else { return }
        let actions = area.touch(phase, at: point, time: CACurrentMediaTime())
        if !actions.isEmpty { fire(actions) }
    }
}
