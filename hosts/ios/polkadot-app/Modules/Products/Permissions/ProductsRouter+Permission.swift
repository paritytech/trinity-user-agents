import Products
import UIKitExt

/// Presents ``ProductPermissionPrompt`` as a bottom sheet above the host
/// product view controller; delivers a denial when it cannot be shown.
public extension ProductsRouting {
    @discardableResult
    func showPrompt(context: ProductPermissionContext) -> ProductPresentationCancellation {
        let promptView = ProductPermissionPromptViewFactory.createView(context: context)

        return present(view: promptView) { context.deliver(.deny) }
    }
}

extension ProductsRouter: @retroactive ProductPermissionRouting {}
