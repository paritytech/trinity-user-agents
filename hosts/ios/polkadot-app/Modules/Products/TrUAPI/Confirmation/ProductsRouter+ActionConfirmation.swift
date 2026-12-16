import Products

extension ProductsRouting {
    @discardableResult
    func showActionConfirmation(context: TrUAPIActionConfirmationContext) -> ProductPresentationCancellation {
        let view = TrUAPIActionPromptViewFactory.createView(context: context)
        return present(view: view) { context.deliver(false) }
    }
}
