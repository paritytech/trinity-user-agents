import Products
import UIKitExt

/// Presents the resource allocation approval bottom sheet above the host
/// product view controller; delivers a rejection when it cannot be shown.
public extension ProductsRouting {
    @discardableResult
    func showAllowancePrompt(context: AllowancePromptContext) -> ProductPresentationCancellation {
        let promptView = AllowancePromptViewFactory.createView(context: context)

        return present(view: promptView) { context.deliver(.rejected) }
    }
}

extension ProductsRouter: @retroactive AllowancePromptRouting {}
