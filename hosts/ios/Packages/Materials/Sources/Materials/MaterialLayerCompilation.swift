import Foundation
import GPURendering
import Metal
import TrUAPIHost

struct CompiledLayer {
    let binding: MaterialBinding
    let pipeline: MTLRenderPipelineState
    /// Only the stack's last layer blends over the frame, so only it starts from a cleared texture.
    let loadAction: MTLLoadAction
    /// By argument index. `prepare` checks every image slot has one.
    let images: [UInt32: MTLTexture]
    /// Whether the layer reads the node's children, as the Base or as the input of the first layer.
    let readsBase: Bool
}

struct LayerCompilation: Sendable {
    let index: Int
    let outcome: Result<CompiledLayer, MaterialLayerFailure>
    let milliseconds: Double
}

extension MaterialStackRenderer {
    static func compileLayer(
        _ layer: ReadyLayer,
        index: Int,
        isLastLayer: Bool,
        textures: [UInt32: MTLTexture],
        context: GPUContextProtocol
    ) async -> LayerCompilation {
        let started = Date()
        let outcome: Result<CompiledLayer, MaterialLayerFailure>
        do {
            let compiled = try await compile(
                layer,
                index: index,
                isLastLayer: isLastLayer,
                textures: textures,
                context: context
            )
            outcome = .success(compiled)
        } catch {
            outcome = .failure(MaterialLayerFailure(layer: index, cause: error))
        }
        let milliseconds = Date().timeIntervalSince(started) * 1_000
        return LayerCompilation(index: index, outcome: outcome, milliseconds: milliseconds)
    }

    static func compile(
        _ layer: ReadyLayer,
        index: Int,
        isLastLayer: Bool,
        textures: [UInt32: MTLTexture],
        context: GPUContextProtocol
    ) async throws -> CompiledLayer {
        let binding = MaterialBinding(
            layer: layer,
            inputIsFloat: index > 0,
            floatFilterable: context.device.supports32BitFloatFiltering
        )
        if let missing = binding.slots.compactMap(\.imageArgument).first(where: { textures[$0] == nil }) {
            throw MaterialStackRendererError.imageMissing(argument: missing)
        }
        let pipeline = try await context.pipeline(pipelineDescription(of: layer, isLastLayer: isLastLayer))
        return CompiledLayer(
            binding: binding,
            pipeline: pipeline.state,
            loadAction: isLastLayer ? .clear : .dontCare,
            images: textures,
            readsBase: binding.slots.enumerated().contains { slot, source in
                (source == .base || (source == .input && index == 0)) && pipeline.readsFragmentTexture(at: slot)
            }
        )
    }

    /// Puts the pipelines of `layers` in the context's cache and loads nothing else. A failure is left for the
    /// renderer that draws them to report.
    static func compileAhead(_ layers: [ReadyLayer], context: GPUContextProtocol) async {
        for (index, layer) in layers.enumerated() {
            _ = try? await context.pipeline(pipelineDescription(of: layer, isLastLayer: index == layers.count - 1))
        }
    }

    private static func pipelineDescription(of layer: ReadyLayer, isLastLayer: Bool) -> GPUPipelineDescription {
        GPUPipelineDescription(
            vertexSource: layer.shader.vertex,
            vertexFunction: "material_vertex",
            fragmentSource: layer.shader.fragment,
            fragmentFunction: "material_fragment",
            // Intermediate layers keep 32-bit float; only the last one writes the 8-bit surface.
            pixelFormat: isLastLayer ? .bgra8Unorm : .rgba32Float,
            vertexLayout: .float2Position,
            blending: isLastLayer ? .sourceOver : .none
        )
    }
}
