import TrUAPIHost

/// Starts the core's resolution of a Materials tree, for a face to follow.
protocol MaterialsResolving {
    func resolveMaterials(
        tree: RendererNode,
        context: RenderContext,
        floatFilterable: Bool
    ) throws -> any MaterialsResolutionProtocol
}

/// One tree's resolution, as a face follows it.
protocol MaterialsResolutionProtocol {
    var resolved: AsyncStream<ResolvedMaterials> { get }
    func report(node: UInt32, material: Bytes32?, reason: MaterialFailure)
    func cancel()
}

extension MaterialsResolution: MaterialsResolutionProtocol {}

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
