import UIKit
import UIKitExt

/// The line every product router's views wait in.
///
/// UIKit drops a presentation on a screen that is opening or closing, without
/// telling anyone, and several routers present over the same screens. So views
/// from all of them take turns: each is presented once the topmost screen's
/// transition has finished, and a prompt only after the prompt before it is
/// closed. A view that stacks, such as a funding screen, does not hold up the
/// views behind it once it is on screen.
@MainActor
public final class ProductPresentationQueue {
    public nonisolated static let shared = ProductPresentationQueue()

    struct Request {
        let controller: UIViewController
        let owner: UUID
        let anchor: @MainActor () -> UIViewController?
        let stacks: Bool
        let isWanted: @MainActor () -> Bool
        let onDrop: @MainActor () -> Void
    }

    private var requests: [Request] = []
    /// The prompt presented last, until it is closed.
    private weak var current: UIViewController?
    /// A wait for the topmost screen to settle is scheduled.
    private var isWaiting = false

    public nonisolated init() {}

    func enqueue(_ request: Request) {
        requests.append(request)
        presentNext()
    }

    /// Takes `controller` out of the line if it is still waiting, and runs
    /// its `onDrop`.
    func withdraw(_ controller: UIViewController) {
        guard let index = requests.firstIndex(where: { $0.controller === controller }) else {
            return
        }
        requests.remove(at: index).onDrop()
    }

    func dropRequests(of owner: UUID) {
        let dropped = requests.filter { $0.owner == owner }
        requests.removeAll { $0.owner == owner }
        dropped.forEach { $0.onDrop() }
    }
}

private extension ProductPresentationQueue {
    func presentNext() {
        guard let next = requests.first, !isWaiting else {
            return
        }

        if let current, isOnScreen(current) {
            watchCover(of: current)
            return
        }

        guard next.isWanted(), let top = next.anchor()?.topmostPresented else {
            dropFirst()
            return
        }

        if let transition = top.transitionCoordinator {
            wait(for: transition)
            return
        }

        guard top.viewIfLoaded?.window != nil else {
            dropFirst()
            return
        }

        requests.removeFirst()
        top.present(next.controller, animated: true)

        // Set at once when UIKit takes the presentation.
        guard next.controller.presentingViewController != nil else {
            next.onDrop()
            presentNext()
            return
        }

        if !next.stacks {
            current = next.controller
            watch(next.controller)
        }
        presentNext()
    }

    func wait(for transition: UIViewControllerTransitionCoordinator) {
        isWaiting = true
        let isQueued = transition.animate(alongsideTransition: nil) { [weak self] _ in
            self?.presentNextAfterUIKit()
        }
        if !isQueued {
            presentNextAfterUIKit()
        }
    }

    /// Runs on the next main queue turn, once UIKit has finished the
    /// transition's bookkeeping, so the topmost screen reads as settled.
    func presentNextAfterUIKit() {
        isWaiting = true
        Task { @MainActor [weak self] in
            self?.isWaiting = false
            self?.presentNext()
        }
    }

    /// The head of the line cannot be shown: the product asking for it is
    /// gone or no longer waits, or its anchor is off the window.
    func dropFirst() {
        requests.removeFirst().onDrop()
        presentNext()
    }

    /// Covered by another screen still counts as on screen.
    func isOnScreen(_ controller: UIViewController) -> Bool {
        controller.presentingViewController != nil && !controller.isBeingDismissed
    }

    /// A prompt covered by a full-screen view is off the window, so it sends
    /// nothing when the whole stack is dismissed at once. The topmost view
    /// over it does.
    func watchCover(of controller: UIViewController) {
        guard controller.viewIfLoaded?.window == nil else {
            return
        }
        var cover = controller
        while let above = cover.presentedViewController {
            cover = above
        }
        watch(cover)
    }

    func watch(_ controller: UIViewController) {
        guard !controller.view.subviews.contains(where: { $0 is ClosingObserver }) else {
            return
        }
        controller.view.addSubview(ClosingObserver { [weak self] in
            self?.presentNextAfterUIKit()
        })
    }
}

/// Sits in a presented view and reports when it leaves the window: the view
/// was closed, or another screen covers it.
private final class ClosingObserver: UIView {
    private let onLeaveWindow: () -> Void

    init(onLeaveWindow: @escaping () -> Void) {
        self.onLeaveWindow = onLeaveWindow
        super.init(frame: .zero)
        isHidden = true
        isUserInteractionEnabled = false
    }

    @available(*, unavailable)
    required init?(coder _: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        if window == nil {
            onLeaveWindow()
        }
    }
}
