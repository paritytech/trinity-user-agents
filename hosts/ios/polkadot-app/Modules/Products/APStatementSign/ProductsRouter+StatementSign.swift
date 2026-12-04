import Products
import UIKitExt

/// Presents the statement-sign confirmation; delivers a rejection when it cannot be shown.
extension ProductsRouting {
    func showStatementSignPrompt(context: StatementSignConfirmationContext) {
        let promptView = StatementSignPromptViewFactory.createView(context: context)

        present(view: promptView) { context.deliver(.rejected) }
    }
}
