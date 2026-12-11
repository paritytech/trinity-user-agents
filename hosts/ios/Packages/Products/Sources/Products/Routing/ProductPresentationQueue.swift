import UIKit
import UIKitExt

/// The window that owns the queue product views wait in.
@MainActor
public protocol ProductPresentationQueueProviding: AnyObject {
    var productPresentationQueue: ProductPresentationQueue { get }
}

/// Takes back a view handed to ``ProductsRouting/present(view:onDrop:)``.
@MainActor
public struct ProductPresentationCancellation {
    private let action: @MainActor () -> Void

    public init(_ action: @escaping @MainActor () -> Void) {
        self.action = action
    }

    public static var none: ProductPresentationCancellation {
        ProductPresentationCancellation {}
    }

    public func cancel() {
        action()
    }
}

/// The line product views wait in, one per window.
///
/// UIKit drops a presentation on a screen that is opening or closing, without
/// telling anyone, and several routers present over the same screens. So views
/// from all of them take turns: each is presented once the topmost screen's
/// transition has finished, and after the view holding the queue is closed.
@MainActor
public final class ProductPresentationQueue {
    struct Request {
        let controller: UIViewController
        let owner: UUID
        let anchor: @MainActor () -> UIViewController?
        let holdsQueue: Bool
        let onDrop: @MainActor () -> Void
    }

    private var requests: [Request] = []
    /// The view presented last that holds the queue, until it is closed.
    private weak var current: UIViewController?
    /// A wait for the topmost screen to settle is scheduled.
    private var isWaiting = false

    public init(window: PresentationReportingWindow) {
        window.onSubviewRemoved = { [weak self] in
            self?.windowLostSubview()
        }
    }

    var waitingCount: Int {
        requests.count
    }

    /// No look at the screen is scheduled, so nothing moves until the screen
    /// changes.
    var isSettled: Bool {
        !isWaiting
    }

    func enqueue(_ request: Request) -> ProductPresentationCancellation {
        requests.append(request)
        presentNext()
        return ProductPresentationCancellation { [weak self, weak controller = request.controller] in
            guard let controller else {
                return
            }
            self?.cancel(controller)
        }
    }

    func dropRequests(of owner: UUID) {
        let dropped = requests.filter { $0.owner == owner }
        requests.removeAll { $0.owner == owner }
        dropped.forEach { $0.onDrop() }
    }
}

private extension ProductPresentationQueue {
    /// A view still waiting leaves the line and runs its `onDrop`. One on
    /// screen closes from its presenter, so its own alert closes with it,
    /// unless another request's prompt is over it, which would close
    /// unanswered with it.
    func cancel(_ controller: UIViewController) {
        if let index = requests.firstIndex(where: { $0.controller === controller }) {
            requests.remove(at: index).onDrop()
            return
        }
        guard
            let presenter = controller.presentingViewController,
            !controller.isBeingDismissed,
            hasOnlyItsOwnAlertAbove(controller)
        else {
            return
        }
        presenter.dismiss(animated: true)
    }

    func windowLostSubview() {
        guard !requests.isEmpty else {
            return
        }
        presentNextAfterUIKit()
    }

    func presentNext() {
        guard let next = requests.first, !isWaiting else {
            return
        }

        if let current, isOnScreen(current) {
            return
        }

        guard let top = next.anchor()?.topmostPresented else {
            dropFirst()
            return
        }

        // A screen that is opening loses nothing from the window, so only its
        // transition tells when it has settled.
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

        if next.holdsQueue {
            current = next.controller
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
    /// gone, or its anchor is off the window.
    func dropFirst() {
        requests.removeFirst().onDrop()
        presentNext()
    }

    /// Covered by another screen still counts as on screen.
    func isOnScreen(_ controller: UIViewController) -> Bool {
        controller.presentingViewController != nil && !controller.isBeingDismissed
    }

    /// Product prompts are never system alerts, so an alert directly over a
    /// view is the view's own.
    func hasOnlyItsOwnAlertAbove(_ controller: UIViewController) -> Bool {
        guard let above = controller.presentedViewController else {
            return true
        }
        return above is UIAlertController && above.presentedViewController == nil
    }
}
