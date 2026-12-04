import Products
import UIKit
import UIKitExt

/// Bridges a host screen's decision to the rust-core future, resolving exactly
/// once. Rust-side cancellation answers `cancelled` without waiting for the
/// screen and closes the pending `screen`; a decision arriving afterwards is
/// discarded.
func awaitDecision<Decision: Sendable>(
    cancelled: Decision,
    present: @escaping @MainActor (PendingDecision<Decision>) async -> Decision
) async -> Decision {
    let pending = PendingDecision(cancelled: cancelled)
    return await withTaskCancellationHandler {
        await withCheckedContinuation { continuation in
            Task { @MainActor in
                guard pending.begin(continuation) else {
                    return
                }
                let verdict = await present(pending)
                pending.finish(verdict)
            }
        }
    } onCancel: {
        Task { @MainActor in pending.cancel() }
    }
}

/// Resume-once state for one host screen. All mutable state is
/// MainActor-confined; a cancellation racing ahead of `begin` resolves the
/// incoming continuation with `cancelled` instead of leaking it.
@MainActor
final class PendingDecision<Decision: Sendable> {
    /// Closed when the core stops waiting before it answers, unless another
    /// request's prompt is over it, or taken out of the queue while it still
    /// waits its turn there.
    private weak var screen: UIViewController?
    private weak var router: ProductsRouter?
    private(set) var isFinished = false
    private var continuation: CheckedContinuation<Decision, Never>?
    private let cancelled: Decision

    nonisolated init(cancelled: Decision) {
        self.cancelled = cancelled
    }

    /// Returns false when the decision already finished (e.g. cancelled
    /// before the screen task ran); the continuation is resolved either way.
    func begin(_ continuation: CheckedContinuation<Decision, Never>) -> Bool {
        guard !isFinished else {
            continuation.resume(returning: cancelled)
            return false
        }
        self.continuation = continuation
        return true
    }

    func finish(_ verdict: Decision) {
        guard !isFinished else {
            return
        }
        isFinished = true
        continuation?.resume(returning: verdict)
        continuation = nil
    }

    func cancel() {
        guard !isFinished else {
            return
        }
        finish(cancelled)
        guard let screen else {
            return
        }
        guard screen.presentingViewController != nil else {
            router?.withdraw(view: screen)
            return
        }
        guard hasOnlyItsOwnAlertAbove(screen) else {
            return
        }
        // From its presenter, so the screen's own alert closes with it.
        screen.presentingViewController?.dismiss(animated: true)
    }

    /// `router` for this decision's screen: the screen is shown only while
    /// the core still waits, and is withdrawn from the queue when it stops.
    func presenting(on router: ProductsRouter) -> ProductsRouting {
        self.router = router
        return PendingDecisionRouter(router: router, decision: self)
    }

    fileprivate func track(_ screen: UIViewController) {
        self.screen = screen
    }

    /// Product prompts are never system alerts, so an alert directly over the
    /// screen is the screen's own. Anything else is another request's prompt,
    /// which would close unanswered with the screen, so the screen stays up.
    private func hasOnlyItsOwnAlertAbove(_ screen: UIViewController) -> Bool {
        guard let above = screen.presentedViewController else {
            return true
        }
        return above is UIAlertController && above.presentedViewController == nil
    }
}

@MainActor
private final class PendingDecisionRouter<Decision: Sendable>: ProductsRouting {
    private let router: ProductsRouter
    private weak var decision: PendingDecision<Decision>?

    init(router: ProductsRouter, decision: PendingDecision<Decision>) {
        self.router = router
        self.decision = decision
    }

    func setPresentationView(_ view: ControllerBackedProtocol) {
        router.setPresentationView(view)
    }

    var isReady: Bool {
        router.isReady
    }

    func present(view: ControllerBackedProtocol, onDrop: @escaping @MainActor () -> Void) {
        decision?.track(view.controller)
        router.present(
            view: view,
            isWanted: { [weak decision] in decision?.isFinished == false },
            onDrop: onDrop
        )
    }
}
