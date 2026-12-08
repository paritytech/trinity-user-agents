import Products
import UIKitExt

/// Product signing confirmation: resolves a core signing decision and delivers a
/// rejection when no view is attached.
extension ProductsRouting {
    func showSignConfirmation(with context: any ProductsSignConfirmContextProtocol) {
        let confirmationView = ProductsSignConfirmViewFactory.createView(context: context)

        if !present(view: confirmationView) {
            context.deliver(false)
        }
    }
}
