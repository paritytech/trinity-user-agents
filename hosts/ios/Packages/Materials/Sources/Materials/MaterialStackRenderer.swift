import CoreGraphics
import Foundation
import GPURendering
import Metal
import Observation
import simd
import TrUAPIHost

/// A layer that cannot be drawn. `layer` is its index in drawing order.
struct MaterialLayerFailure: Error, CustomStringConvertible {
    let layer: Int
    let cause: Error

    var description: String {
        "layer \(layer): \(cause)"
    }
}

enum MaterialStackRendererError: Error {
    case notPrepared
    case scratchUnavailable
    /// A texture slot names an argument that holds no loaded image.
    case imageMissing(argument: UInt32)
}

/// Draws one node's ready layers in order over its base, each layer reading the output of the one before it.
@Observable
public final class MaterialStackRenderer: GPURenderableProtocol {
    public let family: GPURendererFamily = .materials
    public let wantsContinuousFrames: Bool
    public let wantsMotion: Bool

    /// How long each layer's pipeline took to get, in milliseconds. A cached pipeline takes next to none.
    @ObservationIgnored public private(set) var compileMilliseconds: [Double] = []
    /// Counts the Bases uploaded. Views observe it to redraw once the first Base is in.
    private(set) var baseRevision = 0
    /// Whether a Base has been uploaded. Until then the renderer draws nothing over its node.
    var hasBase: Bool { baseRevision > 0 }

    private static let quadCorners: [SIMD2<Float>] = [SIMD2(-1, -1), SIMD2(1, -1), SIMD2(-1, 1), SIMD2(1, 1)]

    private let layers: [ReadyLayer]
    private let noiseSeed: UInt32
    private let images: MaterialImages
    private let noiseCache: MaterialNoiseCache
    @ObservationIgnored private var context: GPUContextProtocol?
    @ObservationIgnored private var compiled: [CompiledLayer] = []
    @ObservationIgnored private var noise: MTLTexture?
    @ObservationIgnored private var base: MTLTexture?
    @ObservationIgnored private var scratch: [MTLTexture] = []

    /// `images` holds every image argument of `layers`, loaded and checked.
    init(layers: [ReadyLayer], noiseSeed: UInt32, images: MaterialImages, noiseCache: MaterialNoiseCache) {
        self.layers = layers
        self.noiseSeed = noiseSeed
        self.images = images
        self.noiseCache = noiseCache
        wantsContinuousFrames = layers.contains { $0.shader.readsTime || $0.shader.readsMotion }
        wantsMotion = layers.contains { $0.shader.readsMotion }
    }

    public func prepare(context: GPUContextProtocol) async throws {
        var compiledLayers: [CompiledLayer] = []
        var milliseconds: [Double] = []
        for (index, layer) in layers.enumerated() {
            let started = Date()
            do {
                try await compiledLayers.append(compile(layer, index: index, context: context))
            } catch {
                throw MaterialLayerFailure(layer: index, cause: error)
            }
            try Task.checkCancellation()
            milliseconds.append(Date().timeIntervalSince(started) * 1_000)
        }
        noise = try await noiseCache.texture(seed: noiseSeed)
        compiled = compiledLayers
        compileMilliseconds = milliseconds
        self.context = context
    }

    func setBase(_ image: CGImage) throws {
        guard let context else { throw MaterialStackRendererError.notPrepared }
        base = try context.texture(from: image)
        baseRevision += 1
    }

    public func encode(frame: GPUFrame, into commandBuffer: MTLCommandBuffer, target: MTLTexture) {
        guard let base, let noise, let context, let pingPong = scratchTextures(matching: target) else {
            clear(target, into: commandBuffer)
            return
        }
        let inputs = MaterialFrameInputs(frame: frame, target: target)
        var input = base
        for (index, compiledLayer) in compiled.enumerated() {
            let output = index == compiled.count - 1 ? target : pingPong[index % 2]
            let binding = compiledLayer.binding
            let floatSamplers = binding.shaderFiltered.map { $0 ? context.nearestClamp : context.linearClamp }
            let textures = binding.slots.enumerated().compactMap { slot, source -> (MTLTexture, MTLSamplerState)? in
                switch source {
                case .base:
                    (base, context.linearClamp)
                case .input:
                    (input, floatSamplers[slot])
                case .noise:
                    (noise, context.nearestRepeat)
                case let .image(argument):
                    compiledLayer.images[argument].map { ($0, floatSamplers[slot]) }
                }
            }
            encode(compiledLayer, into: commandBuffer, output: output, textures: textures, inputs: inputs)
            input = output
        }
    }
}

private struct CompiledLayer {
    let binding: MaterialBinding
    let pipeline: MTLRenderPipelineState
    /// By argument index. `prepare` checks every image slot has one.
    let images: [UInt32: MTLTexture]
}

private extension MaterialStackRenderer {
    func compile(_ layer: ReadyLayer, index: Int, context: GPUContextProtocol) async throws -> CompiledLayer {
        let binding = MaterialBinding(
            layer: layer,
            inputIsFloat: index > 0,
            floatFilterable: context.device.supports32BitFloatFiltering
        )
        let textures = try imageTextures(for: binding, layer: index, context: context)
        let isLastLayer = index == layers.count - 1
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
        return CompiledLayer(binding: binding, pipeline: pipeline, images: textures)
    }

    func imageTextures(
        for binding: MaterialBinding,
        layer: Int,
        context: GPUContextProtocol
    ) throws -> [UInt32: MTLTexture] {
        var textures: [UInt32: MTLTexture] = [:]
        for case let .image(argument) in binding.slots where textures[argument] == nil {
            guard let image = images[layer]?[argument] else {
                throw MaterialStackRendererError.imageMissing(argument: argument)
            }
            textures[argument] = try context.texture(floatChannels: image.channels, from: image.image)
        }
        return textures
    }

    func encode(
        _ compiledLayer: CompiledLayer,
        into commandBuffer: MTLCommandBuffer,
        output: MTLTexture,
        textures: [(MTLTexture, MTLSamplerState)],
        inputs: MaterialFrameInputs
    ) {
        let pass = MTLRenderPassDescriptor()
        pass.colorAttachments[0].texture = output
        pass.colorAttachments[0].loadAction = .clear
        pass.colorAttachments[0].clearColor = MTLClearColorMake(0, 0, 0, 0)
        pass.colorAttachments[0].storeAction = .store
        guard let encoder = commandBuffer.makeRenderCommandEncoder(descriptor: pass) else { return }

        let vertexBlock = compiledLayer.binding.uniformWords(stage: .vertex, inputs: inputs)
        let fragmentBlock = compiledLayer.binding.uniformWords(stage: .fragment, inputs: inputs)
        encoder.setRenderPipelineState(compiledLayer.pipeline)
        encoder.setCullMode(.none)
        encoder.setFrontFacing(.counterClockwise)
        encoder.setVertexBytes(
            Self.quadCorners,
            length: MemoryLayout<SIMD2<Float>>.stride * Self.quadCorners.count,
            index: 0
        )
        encoder.setVertexBytes(vertexBlock, length: vertexBlock.count * MemoryLayout<UInt32>.stride, index: 1)
        encoder.setFragmentBytes(fragmentBlock, length: fragmentBlock.count * MemoryLayout<UInt32>.stride, index: 0)
        for (slot, (texture, sampler)) in textures.enumerated() {
            encoder.setFragmentTexture(texture, index: slot)
            encoder.setFragmentSamplerState(sampler, index: slot)
        }
        encoder.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4)
        encoder.endEncoding()
    }

    func clear(_ target: MTLTexture, into commandBuffer: MTLCommandBuffer) {
        let pass = MTLRenderPassDescriptor()
        pass.colorAttachments[0].texture = target
        pass.colorAttachments[0].loadAction = .clear
        pass.colorAttachments[0].clearColor = MTLClearColorMake(0, 0, 0, 0)
        pass.colorAttachments[0].storeAction = .store
        commandBuffer.makeRenderCommandEncoder(descriptor: pass)?.endEncoding()
    }

    func scratchTextures(matching target: MTLTexture) -> [MTLTexture]? {
        if let first = scratch.first, first.width == target.width, first.height == target.height {
            return scratch
        }
        guard let device = context?.device else { return nil }
        let descriptor = MTLTextureDescriptor.texture2DDescriptor(
            pixelFormat: .rgba32Float,
            width: target.width,
            height: target.height,
            mipmapped: false
        )
        descriptor.usage = [.renderTarget, .shaderRead]
        descriptor.storageMode = .private
        let textures = (0 ..< 2).compactMap { _ in device.makeTexture(descriptor: descriptor) }
        guard textures.count == 2 else { return nil }
        scratch = textures
        return textures
    }
}

private extension MaterialFrameInputs {
    init(frame: GPUFrame, target: MTLTexture) {
        let motion = frame.motion.map { MaterialMotion(deviceToWorld: $0.rotationMatrix.deviceToWorldRows) } ?? .still
        self.init(
            time: Float(frame.time),
            tilt: motion.tilt,
            orientation: motion.orientation,
            rotation: simd_float3x3(columns: motion.rotation),
            resolution: SIMD2(Float(target.width), Float(target.height))
        )
    }
}

private extension simd_float3x3 {
    /// `values` holds the matrix column after column, as `MaterialMotion.rotation` does.
    init(columns values: [Float]) {
        self.init(
            SIMD3(values[0], values[1], values[2]),
            SIMD3(values[3], values[4], values[5]),
            SIMD3(values[6], values[7], values[8])
        )
    }
}
