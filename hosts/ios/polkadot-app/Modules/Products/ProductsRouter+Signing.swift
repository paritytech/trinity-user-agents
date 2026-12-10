import Products
import UIKitExt

/// Product signing confirmation: resolves a core signing decision and delivers a
/// rejection when it cannot be shown.
extension ProductsRouting {
    func showSignConfirmation(with context: any ProductsSignConfirmContextProtocol) {
        let confirmationView = ProductsSignConfirmViewFactory.createView(context: context)

        present(view: confirmationView) { context.deliver(false) }
    }
}
