import Products
import UIKitExt

/// Product signing presentation. `showSigning` drives the full flow (signs and
/// replies through the context), reports whether the sheet could be built and
/// runs `onDrop` when it is never shown; `showSignConfirmation` only resolves a
/// rust-core decision and delivers a rejection when it cannot be shown.
extension ProductsRouting {
    func showSigning(
        with context: PolkadotSigningContextProtocol,
        onDrop: @escaping @MainActor () -> Void
    ) -> Bool {
        guard let signingView = PolkadotSigningViewFactory.createView(signingContext: context) else {
            return false
        }

        present(view: signingView, onDrop: onDrop)
        return true
    }

    func showSignConfirmation(with context: any ProductsSignConfirmContextProtocol) {
        let confirmationView = ProductsSignConfirmViewFactory.createView(context: context)

        present(view: confirmationView) { context.deliver(false) }
    }
}
