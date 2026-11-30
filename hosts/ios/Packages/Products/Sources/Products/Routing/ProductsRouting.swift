import UIKit
import UIKitExt

/// Anchored presentation surface shared by every product flow. Flows add their
/// concrete `show…` methods as extensions that build a view and hand it to
/// `present(view:onDrop:)`.
@MainActor
public protocol ProductsRouting: AnyObject {
    func setPresentationView(_ view: ControllerBackedProtocol)
    var isReady: Bool { get }
    /// Puts `view` on screen once nothing is in its way. `onDrop` runs
    /// instead when it never gets there: nothing is anchored, the anchor went
    /// away or the router did, so a caller waiting on the view's answer
    /// delivers its own rejection rather than hanging.
    func present(view: ControllerBackedProtocol, onDrop: @escaping @MainActor () -> Void)
}

/// The one shared product router: holds the presentation anchor and presents
/// on its topmost controller. Per-flow presentation lives in `ProductsRouting`
/// extensions co-located with each flow's view factory.
///
/// UIKit drops a presentation on a screen that is opening or closing, without
/// telling anyone, so views wait in a queue: each is presented once the
/// topmost screen's transition has finished, and the next only after it is
/// closed, so two prompts asked for back to back both get answered.
@MainActor
public final class ProductsRouter: ProductsRouting {
    public private(set) weak var presentationView: ControllerBackedProtocol?

    /// Where to present while nothing is anchored, for a flow with no screen
    /// of its own, such as a worker running headless.
    private let fallback: (@MainActor @Sendable () -> ControllerBackedProtocol?)?
    private let stacksViews: Bool

    private var queue: [QueuedView] = []
    /// The view presented last, until it is closed.
    private weak var current: UIViewController?
    /// A wait for the topmost screen to settle is scheduled.
    private var isWaiting = false

    /// - Parameter stacksViews: present each view over the one before it
    ///   instead of after it closes, for a flow that opens its own screens
    ///   over each other.
    public nonisolated init(
        fallback: (@MainActor @Sendable () -> ControllerBackedProtocol?)? = nil,
        stacksViews: Bool = false
    ) {
        self.fallback = fallback
        self.stacksViews = stacksViews
    }

    deinit {
        let drops = queue.map(\.onDrop)
        Task { @MainActor in
            drops.forEach { $0() }
        }
    }

    public func setPresentationView(_ view: ControllerBackedProtocol) {
        presentationView = view
    }

    public var isReady: Bool {
        anchor != nil
    }

    public func present(view: ControllerBackedProtocol, onDrop: @escaping @MainActor () -> Void) {
        guard isReady else {
            onDrop()
            return
        }

        queue.append(QueuedView(controller: view.controller, onDrop: onDrop))
        presentNext()
    }

    private var anchor: ControllerBackedProtocol? {
        presentationView ?? fallback?()
    }
}

private extension ProductsRouter {
    struct QueuedView {
        let controller: UIViewController
        let onDrop: @MainActor () -> Void
    }

    func presentNext() {
        guard !queue.isEmpty, !isWaiting, stacksViews || !isOnScreen(current) else {
            return
        }

        guard let top = anchor?.controller.topmostPresented else {
            dropQueue()
            return
        }

        if let transition = top.transitionCoordinator {
            isWaiting = true
            transition.animate(alongsideTransition: nil) { [weak self] _ in
                self?.presentNextAfterUIKit()
            }
            return
        }

        guard top.viewIfLoaded?.window != nil else {
            dropQueue()
            return
        }

        let next = queue.removeFirst()
        top.present(next.controller, animated: true)

        // Set at once when UIKit takes the presentation.
        guard next.controller.presentingViewController != nil else {
            next.onDrop()
            presentNext()
            return
        }

        current = next.controller
        next.controller.view.addSubview(ClosingObserver { [weak self] in
            self?.presentNextAfterUIKit()
        })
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

    /// Covered by another screen still counts as on screen.
    func isOnScreen(_ controller: UIViewController?) -> Bool {
        guard let controller else {
            return false
        }
        return controller.presentingViewController != nil && !controller.isBeingDismissed
    }

    /// The anchor is gone or off the window: the product asking cannot be
    /// seen, so none of the waiting views can be shown for it.
    func dropQueue() {
        let dropped = queue
        queue.removeAll()
        dropped.forEach { $0.onDrop() }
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
