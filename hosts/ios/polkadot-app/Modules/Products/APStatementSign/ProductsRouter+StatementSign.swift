import Products
import UIKitExt

/// Presents the statement-sign confirmation; delivers a rejection when it cannot be shown.
extension ProductsRouting {
    @discardableResult
    func showStatementSignPrompt(context: StatementSignConfirmationContext) -> ProductPresentationCancellation {
        let promptView = StatementSignPromptViewFactory.createView(context: context)

        return present(view: promptView) { context.deliver(.rejected) }
    }
}
