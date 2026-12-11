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
}

struct LayerCompilation: Sendable {
    let index: Int
    let outcome: Result<CompiledLayer, MaterialLayerFailure>
    let milliseconds: Double
}

private struct ImageTextureKey: Hashable {
    let source: ImageSource
    let channels: Int
}

extension MaterialImages {
    /// Uploads each distinct image once. Each layer gets the textures of its own image arguments, by argument index.
    /// A failed upload names the lowest layer that uses the image.
    func uploadedTextures(context: GPUContextProtocol) throws -> [Int: [UInt32: MTLTexture]] {
        var textures: [ImageTextureKey: MTLTexture] = [:]
        for (layer, layerImages) in sorted(by: { $0.key < $1.key }) {
            for image in layerImages.values {
                let key = ImageTextureKey(source: image.source, channels: image.channels)
                guard textures[key] == nil else { continue }
                do {
                    textures[key] = try context.texture(floatChannels: image.channels, from: image.image)
                } catch {
                    throw MaterialLayerFailure(layer: layer, cause: error)
                }
            }
        }
        return mapValues { layerImages in
            layerImages.compactMapValues { textures[ImageTextureKey(source: $0.source, channels: $0.channels)] }
        }
    }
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
        let pipeline = try await context.pipeline(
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
        )
        return CompiledLayer(
            binding: binding,
            pipeline: pipeline,
            loadAction: isLastLayer ? .clear : .dontCare,
            images: textures
        )
    }
}
