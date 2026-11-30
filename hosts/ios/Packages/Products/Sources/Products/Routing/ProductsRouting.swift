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

/// A product router: holds the presentation anchor and hands views to the
/// ``ProductPresentationQueue``, which presents them on the anchor's topmost
/// controller in turn. Per-flow presentation lives in `ProductsRouting`
/// extensions co-located with each flow's view factory.
@MainActor
public final class ProductsRouter: ProductsRouting {
    public private(set) weak var presentationView: ControllerBackedProtocol?

    /// Where to present while nothing is anchored, for a flow with no screen
    /// of its own, such as a worker running headless.
    private let fallback: (@MainActor @Sendable () -> ControllerBackedProtocol?)?
    private let stacksViews: Bool
    private let queue: ProductPresentationQueue
    private let id = UUID()

    /// - Parameter stacksViews: present each view over the ones before it
    ///   instead of waiting for them to close, for a flow that opens its own
    ///   screens over each other.
    public nonisolated init(
        fallback: (@MainActor @Sendable () -> ControllerBackedProtocol?)? = nil,
        stacksViews: Bool = false,
        queue: ProductPresentationQueue = .shared
    ) {
        self.fallback = fallback
        self.stacksViews = stacksViews
        self.queue = queue
    }

    /// The views still waiting stay in the queue until their `onDrop` has
    /// run, so none answers from its own deinit first.
    deinit {
        let queue = queue
        let id = id
        Task { @MainActor in
            queue.dropRequests(of: id)
        }
    }

    public func setPresentationView(_ view: ControllerBackedProtocol) {
        presentationView = view
    }

    public var isReady: Bool {
        anchor != nil
    }

    public func present(view: ControllerBackedProtocol, onDrop: @escaping @MainActor () -> Void) {
        present(view: view, isWanted: { true }, onDrop: onDrop)
    }

    /// `isWanted` is asked when the view's turn comes; the view is dropped
    /// when the request it answers no longer waits.
    public func present(
        view: ControllerBackedProtocol,
        isWanted: @escaping @MainActor () -> Bool,
        onDrop: @escaping @MainActor () -> Void
    ) {
        queue.enqueue(ProductPresentationQueue.Request(
            controller: view.controller,
            owner: id,
            anchor: { [weak self] in self?.anchor?.controller },
            stacks: stacksViews,
            isWanted: isWanted,
            onDrop: onDrop
        ))
    }

    /// Takes `view` out of the queue if it is still waiting, and runs its
    /// `onDrop`. A view already on screen is left alone.
    public func withdraw(view: UIViewController) {
        queue.withdraw(view)
    }

    private var anchor: ControllerBackedProtocol? {
        presentationView ?? fallback?()
    }
}
