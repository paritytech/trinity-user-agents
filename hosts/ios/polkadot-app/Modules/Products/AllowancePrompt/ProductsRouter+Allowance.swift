import Products
import UIKitExt

/// Presents the resource allocation approval bottom sheet above the host
/// product view controller; delivers a rejection when it cannot be shown.
public extension ProductsRouting {
    func showAllowancePrompt(context: AllowancePromptContext) {
        let promptView = AllowancePromptViewFactory.createView(context: context)

        present(view: promptView) { context.deliver(.rejected) }
    }
}

extension ProductsRouter: @retroactive AllowancePromptRouting {}
