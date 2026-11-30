import Products
import UIKitExt

/// Product signing presentation. `showSigning` drives the full flow (signs and
/// replies through the context) and reports whether the sheet could be built;
/// `showSignConfirmation` only resolves a rust-core decision. Both reject the
/// request when the sheet cannot be shown.
extension ProductsRouting {
    @discardableResult
    func showSigning(with context: PolkadotSigningContextProtocol) -> Bool {
        guard let signingView = PolkadotSigningViewFactory.createView(signingContext: context) else {
            return false
        }

        present(view: signingView) {
            Task { try? await context.rejectRequest() }
        }
        return true
    }

    func showSignConfirmation(with context: any ProductsSignConfirmContextProtocol) {
        let confirmationView = ProductsSignConfirmViewFactory.createView(context: context)

        present(view: confirmationView) { context.deliver(false) }
    }
}
