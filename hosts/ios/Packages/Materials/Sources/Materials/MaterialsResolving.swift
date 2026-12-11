import TrUAPIHost

/// Starts the core's resolution of a Materials tree, for a face to follow.
public protocol MaterialsResolving {
    func resolveMaterials(
        tree: RendererNode,
        context: RenderContext,
        floatFilterable: Bool
    ) async throws -> any MaterialsResolutionProtocol
}

/// One tree's resolution, as a face follows it.
public protocol MaterialsResolutionProtocol {
    var resolved: AsyncStream<ResolvedMaterials> { get }
    func report(node: UInt32, material: Bytes32?, reason: MaterialFailure)
    func cancel()
}

extension MaterialsResolution: MaterialsResolutionProtocol {}
