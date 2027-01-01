import Materials
import os
import TrUAPIHost

/// Records each tree a face asks it to resolve, and starts no resolution.
final class RecordingMaterialsResolver: MaterialsResolving, @unchecked Sendable {
    private let recorded = OSAllocatedUnfairLock(initialState: [RendererNode]())

    var trees: [RendererNode] {
        recorded.withLock { $0 }
    }

    func resolveMaterials(
        tree: RendererNode,
        context _: RenderContext,
        floatFilterable _: Bool
    ) throws -> any MaterialsResolutionProtocol {
        recorded.withLock { $0.append(tree) }
        throw CancellationError()
    }
}
