import Products
import UIKitExt

/// Product signing confirmation: resolves a core signing decision and delivers a
/// rejection when it cannot be shown.
extension ProductsRouting {
    @discardableResult
    func showSignConfirmation(with context: any ProductsSignConfirmContextProtocol) -> ProductPresentationCancellation {
        let confirmationView = ProductsSignConfirmViewFactory.createView(context: context)

        return present(view: confirmationView) { context.deliver(false) }
    }
}
