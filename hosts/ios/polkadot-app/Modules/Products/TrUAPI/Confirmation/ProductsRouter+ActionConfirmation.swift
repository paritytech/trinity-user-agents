import Products

extension ProductsRouting {
    func showActionConfirmation(context: TrUAPIActionConfirmationContext) {
        let view = TrUAPIActionPromptViewFactory.createView(context: context)
        present(view: view) { context.deliver(false) }
    }
}
