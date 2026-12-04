import Products
import UIKitExt

/// Presents the payment request sheet; delivers a rejection when it cannot be shown.
extension ProductsRouting {
    @MainActor
    func showPaymentRequest(context: PaymentRequestContext) {
        guard let view = PaymentRequestViewFactory.createView(context: context) else {
            context.deliverRejected()
            return
        }

        present(view: view) { context.deliverRejected() }
    }
}
