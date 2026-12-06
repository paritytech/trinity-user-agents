import Products
import UIKitExt

/// Presents the sign-vrf confirmation; delivers a rejection when it cannot be shown.
extension ProductsRouting {
    func showSignVrfPrompt(context: SignVrfConfirmationContext) {
        let promptView = SignVrfPromptViewFactory.createView(context: context)

        present(view: promptView) { context.deliver(.rejected) }
    }
}
