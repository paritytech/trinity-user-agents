import Products
import UIKitExt

/// Presents the sign-vrf confirmation; delivers a rejection when it cannot be shown.
extension ProductsRouting {
    @discardableResult
    func showSignVrfPrompt(context: SignVrfConfirmationContext) -> ProductPresentationCancellation {
        let promptView = SignVrfPromptViewFactory.createView(context: context)

        return present(view: promptView) { context.deliver(.rejected) }
    }
}
