import Products
import UIKitExt

/// Presents the create-proof confirmation; delivers a rejection when it cannot be shown.
extension ProductsRouting {
    @discardableResult
    func showCreateProofPrompt(context: CreateProofConfirmationContext) -> ProductPresentationCancellation {
        let promptView = CreateProofPromptViewFactory.createView(context: context)

        return present(view: promptView) { context.deliver(.rejected) }
    }
}
