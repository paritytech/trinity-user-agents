import Foundation

@MainActor
public protocol ProductPermissionRouting: ProductsRouting {
    @discardableResult
    func showPrompt(context: ProductPermissionContext) -> ProductPresentationCancellation
}
