import Materials
import Products
import TrUAPIHost

/// Resolves through the product's running execution, which publishes a node that falls back to Plain to the product.
struct ChatMaterialsResolver: MaterialsResolving {
    enum ResolveError: Error {
        case noRunningExecution(ProductId)
    }

    let productId: ProductId
    let workers: any TrUAPIWorkerManaging

    func resolveMaterials(
        tree: RendererNode,
        context: RenderContext,
        floatFilterable: Bool
    ) throws -> any MaterialsResolutionProtocol {
        guard let execution = workers.currentExecution(of: productId) as? TrUAPIProductExecution else {
            throw ResolveError.noRunningExecution(productId)
        }
        return execution.resolveMaterials(tree: tree, context: context, floatFilterable: floatFilterable)
    }
}
