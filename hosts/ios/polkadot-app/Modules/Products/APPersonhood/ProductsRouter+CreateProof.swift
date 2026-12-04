import Products
import UIKitExt

/// Presents the create-proof confirmation; delivers a rejection when it cannot be shown.
extension ProductsRouting {
    func showCreateProofPrompt(context: CreateProofConfirmationContext) {
        let promptView = CreateProofPromptViewFactory.createView(context: context)

        present(view: promptView) { context.deliver(.rejected) }
    }
}
