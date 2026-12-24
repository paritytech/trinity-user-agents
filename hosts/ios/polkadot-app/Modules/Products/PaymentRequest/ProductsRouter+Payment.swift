import Products
import UIKitExt

/// Presents the payment request sheet; delivers a rejection when it cannot be shown.
extension ProductsRouting {
    @MainActor
    @discardableResult
    func showPaymentRequest(context: PaymentRequestContext) -> ProductPresentationCancellation {
        guard let view = PaymentRequestViewFactory.createView(context: context) else {
            context.deliverRejected()
            return .none
        }

        return present(view: view) { context.deliverRejected() }
    }
}
