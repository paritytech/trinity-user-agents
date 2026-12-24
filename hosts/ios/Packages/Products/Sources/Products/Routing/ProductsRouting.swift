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
    /// away or the router did, or the view was cancelled while it waited, so a
    /// caller waiting on the view's answer delivers its own rejection rather
    /// than hanging.
    @discardableResult
    func present(
        view: ControllerBackedProtocol,
        onDrop: @escaping @MainActor () -> Void
    ) -> ProductPresentationCancellation
}

/// A product router: holds the presentation anchor and hands views to the
/// ``ProductPresentationQueue`` of the window the anchor is in, which presents
/// them on the anchor's topmost controller in turn. Per-flow presentation
/// lives in `ProductsRouting` extensions co-located with each flow's view
/// factory.
@MainActor
public final class ProductsRouter: ProductsRouting {
    public private(set) weak var presentationView: ControllerBackedProtocol?

    /// Where to present while nothing is anchored, for a flow with no screen
    /// of its own, such as a worker running headless.
    private let fallback: (@MainActor @Sendable () -> ControllerBackedProtocol?)?
    private let holdsQueue: Bool
    private let id = UUID()
    private weak var queue: ProductPresentationQueue?

    /// - Parameter holdsQueue: false for a flow that opens its own screens
    ///   over each other, so they neither wait for each other nor hold up
    ///   other views once on screen.
    public nonisolated init(
        fallback: (@MainActor @Sendable () -> ControllerBackedProtocol?)? = nil,
        holdsQueue: Bool = true
    ) {
        self.fallback = fallback
        self.holdsQueue = holdsQueue
    }

    /// The views still waiting stay in the queue until their `onDrop` has
    /// run, so none answers from its own deinit first.
    deinit {
        let queue = queue
        let id = id
        Task { @MainActor in
            queue?.dropRequests(of: id)
        }
    }

    public func setPresentationView(_ view: ControllerBackedProtocol) {
        presentationView = view
    }

    public var isReady: Bool {
        anchor != nil
    }

    @discardableResult
    public func present(
        view: ControllerBackedProtocol,
        onDrop: @escaping @MainActor () -> Void
    ) -> ProductPresentationCancellation {
        guard let queue = anchor.flatMap({ queueProvider(around: $0.controller) })?.productPresentationQueue else {
            onDrop()
            return .none
        }
        self.queue = queue
        return queue.enqueue(ProductPresentationQueue.Request(
            controller: view.controller,
            owner: id,
            anchor: { [weak self] in self?.anchor?.controller },
            holdsQueue: holdsQueue,
            onDrop: onDrop
        ))
    }
}

private extension ProductsRouter {
    var anchor: ControllerBackedProtocol? {
        presentationView ?? fallback?()
    }

    /// The anchor's window, or the window of the screen covering it.
    func queueProvider(around anchor: UIViewController) -> ProductPresentationQueueProviding? {
        let window = anchor.viewIfLoaded?.window ?? anchor.topmostPresented.viewIfLoaded?.window
        return window as? ProductPresentationQueueProviding
    }
}
