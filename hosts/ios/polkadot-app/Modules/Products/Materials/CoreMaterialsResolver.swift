import Materials
import TrUAPIHost

/// Resolves through the shared runtime, which is what the app draws with.
struct CoreMaterialsResolver: MaterialsResolving {
    let runtimeProvider: TrUAPIHostRuntimeProviding

    func resolveMaterials(
        tree: RendererNode,
        context: RenderContext,
        floatFilterable: Bool
    ) throws -> any MaterialsResolutionProtocol {
        try runtimeProvider.sharedRuntime().resolveMaterials(
            tree: tree,
            context: context,
            floatFilterable: floatFilterable
        )
    }
}
