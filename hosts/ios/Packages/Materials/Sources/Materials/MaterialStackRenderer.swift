import CoreGraphics
import Foundation
import GPURendering
import Metal
import Observation
import simd
import TrUAPIHost
import UIKit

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
    case snapshotUnavailable
    /// A texture slot names an argument that holds no loaded image.
    case imageMissing(argument: UInt32)
}

/// Draws one node's ready layers in order over its base, each layer reading the output of the one before it.
@Observable
public final class MaterialStackRenderer: GPURenderableProtocol {
    public let family: GPURendererFamily = .materials
    public let wantsTime: Bool
    public let wantsMotion: Bool
    @ObservationIgnored public var budget = GPUBudgetTracker()

    /// How long each layer's pipeline took to get, in milliseconds. A cached pipeline takes next to none.
    @ObservationIgnored public private(set) var compileMilliseconds: [Double] = []
    /// Counts the Bases uploaded. Views observe it to redraw once the first Base is in.
    private(set) var baseRevision = 0
    /// Counts the times the renderer needs a new Base because it freed the last one.
    private(set) var baseRequests = 0
    /// Whether a Base is held now. Until one is, the renderer draws nothing over its node.
    private(set) var hasBase = false
    /// Whether the surface shows a frame drawn from a Base. Until it does the node's children stay visible; a Base that
    /// replaces a live one keeps it, because the frame before still covers the node.
    private(set) var hasDrawnBase = false

    private static let quadCorners: [SIMD2<Float>] = [SIMD2(-1, -1), SIMD2(1, -1), SIMD2(-1, 1), SIMD2(1, 1)]

    private let layers: [ReadyLayer]
    private let noiseSeed: UInt32
    @ObservationIgnored private var images: MaterialImages
    private let noiseCache: MaterialNoiseCache
    private let staticLayerCount: Int
    @ObservationIgnored private var context: GPUContextProtocol?
    @ObservationIgnored private var compiled: [CompiledLayer] = []
    @ObservationIgnored private var noise: MTLTexture?
    @ObservationIgnored private var base: MTLTexture?
    @ObservationIgnored private var scratch: [MTLTexture] = []
    @ObservationIgnored private var scratchSize: (width: Int, height: Int)?
    @ObservationIgnored private var staticImage: MTLTexture?
    @ObservationIgnored private var staticImageBaseRevision: Int?
    @ObservationIgnored private var surfacesInWindow = 0

    /// Whether at least one surface shows this renderer in a window.
    var isInWindow: Bool { surfacesInWindow > 0 }

    /// `images` holds every image argument of `layers`, loaded and checked.
    init(layers: [ReadyLayer], noiseSeed: UInt32, images: MaterialImages, noiseCache: MaterialNoiseCache) {
        self.layers = layers
        self.noiseSeed = noiseSeed
        self.images = images
        self.noiseCache = noiseCache
        wantsTime = layers.contains { $0.shader.readsTime }
        wantsMotion = layers.contains { $0.shader.readsMotion }
        staticLayerCount = layers.prefix(while: { !$0.shader.readsTime && !$0.shader.readsMotion }).count
    }

    /// Uploads the images and compiles the layers, and runs only once because success releases the decoded images.
    public func prepare(context: GPUContextProtocol) async throws {
        let layers = layers
        let layerTextures = try Self.uploadImages(images, context: context)
        let compilations = await withTaskGroup(of: LayerCompilation.self) { group in
            for (index, layer) in layers.enumerated() {
                group.addTask {
                    await Self.compileLayer(
                        layer,
                        index: index,
                        isLastLayer: index == layers.count - 1,
                        textures: layerTextures[index] ?? [:],
                        context: context
                    )
                }
            }
            var collected: [LayerCompilation] = []
            for await compilation in group {
                collected.append(compilation)
            }
            return collected.sorted { $0.index < $1.index }
        }
        try Task.checkCancellation()
        var compiledLayers: [CompiledLayer] = []
        var milliseconds: [Double] = []
        for compilation in compilations {
            try compiledLayers.append(compilation.outcome.get())
            milliseconds.append(compilation.milliseconds)
        }
        noise = try await noiseCache.texture(seed: noiseSeed)
        compiled = compiledLayers
        images = [:]
        compileMilliseconds = milliseconds
        self.context = context
    }

    func setBase(width: Int, height: Int, draw: (CGContext) -> Void) throws {
        try installBase(makeBaseTexture(width: width, height: height, draw: draw))
    }

    /// Takes the Base from the live `view`, which must be in a window. It draws after pending screen updates, because a
    /// hosted view's last committed render can still show what its state has already replaced, such as an image's
    /// spinner.
    @MainActor
    func setBase(snapshotOf view: UIView, size: CGSize, scale: CGFloat) throws {
        guard view.window != nil else { throw MaterialStackRendererError.snapshotUnavailable }
        try setBase(size: size, scale: scale) { view.drawHierarchy(in: $0, afterScreenUpdates: true) }
    }

    /// Draws UIKit content, which is y-down, upright into the Base. A false from `draw` leaves the Base as it was.
    @MainActor
    func setBase(size: CGSize, scale: CGFloat, drawingUpright draw: (CGRect) -> Bool) throws {
        let pixelWidth = Int((size.width * scale).rounded(.up))
        let pixelHeight = Int((size.height * scale).rounded(.up))
        var drew = false
        let texture = try makeBaseTexture(width: pixelWidth, height: pixelHeight) { bitmap in
            UIGraphicsPushContext(bitmap)
            bitmap.translateBy(x: 0, y: CGFloat(pixelHeight))
            bitmap.scaleBy(x: scale, y: -scale)
            drew = draw(CGRect(origin: .zero, size: size))
            UIGraphicsPopContext()
        }
        guard drew else { throw MaterialStackRendererError.snapshotUnavailable }
        installBase(texture)
    }

    public func surfaceDidChange(isInWindow: Bool) {
        guard isInWindow else {
            guard surfacesInWindow > 0 else { return }
            surfacesInWindow -= 1
            guard surfacesInWindow == 0 else { return }
            base = nil
            hasBase = false
            hasDrawnBase = false
            scratch = []
            scratchSize = nil
            staticImage = nil
            staticImageBaseRevision = nil
            return
        }
        surfacesInWindow += 1
        if surfacesInWindow == 1, baseRevision > 0, !hasBase {
            baseRequests += 1
        }
    }

    public func encode(frame: GPUFrame, into commandBuffer: MTLCommandBuffer, target: MTLTexture) {
        guard
            let base, let noise, let context,
            let scratch = scratchTextures(matching: target, context: context)
        else {
            clear(target, into: commandBuffer)
            return
        }
        let resources = FrameResources(
            base: base,
            noise: noise,
            context: context,
            inputs: MaterialFrameInputs(frame: frame, target: target),
            scratch: scratch
        )
        guard cachesStaticLayers else {
            markBaseDrawnWhenCompleted(commandBuffer)
            encodeLayers(0 ..< compiled.count, from: base, to: target, into: commandBuffer, resources: resources)
            return
        }
        guard let image = staticImageTexture(matching: target, context: context) else {
            clear(target, into: commandBuffer)
            return
        }
        if staticImageBaseRevision != baseRevision {
            encodeLayers(0 ..< staticLayerCount, from: base, to: image, into: commandBuffer, resources: resources)
            staticImageBaseRevision = baseRevision
        }
        markBaseDrawnWhenCompleted(commandBuffer)
        encodeLayers(
            staticLayerCount ..< compiled.count,
            from: image,
            to: target,
            into: commandBuffer,
            resources: resources
        )
    }
}

private struct CompiledLayer {
    let binding: MaterialBinding
    let pipeline: MTLRenderPipelineState
    /// Only the stack's last layer blends over the frame, so only it starts from a cleared texture.
    let loadAction: MTLLoadAction
    /// By argument index. `prepare` checks every image slot has one.
    let images: [UInt32: MTLTexture]
}

private struct ImageTextureKey: Hashable {
    let source: ImageSource
    let channels: Int
}

private struct LayerCompilation: Sendable {
    let index: Int
    let outcome: Result<CompiledLayer, MaterialLayerFailure>
    let milliseconds: Double
}

/// What every layer of one frame reads.
private struct FrameResources {
    let base: MTLTexture
    let noise: MTLTexture
    let context: GPUContextProtocol
    let inputs: MaterialFrameInputs
    let scratch: [MTLTexture]
}

private extension MaterialStackRenderer {
    func makeBaseTexture(width: Int, height: Int, draw: (CGContext) -> Void) throws -> MTLTexture {
        guard let context else { throw MaterialStackRendererError.notPrepared }
        return try context.texture(width: width, height: height, draw: draw)
    }

    func installBase(_ texture: MTLTexture) {
        base = texture
        hasBase = true
        baseRevision += 1
    }

    /// Uploads each distinct image once. Each layer gets the textures of its own image arguments, by argument index.
    /// A failed upload names the lowest layer that uses the image.
    static func uploadImages(
        _ images: MaterialImages,
        context: GPUContextProtocol
    ) throws -> [Int: [UInt32: MTLTexture]] {
        var textures: [ImageTextureKey: MTLTexture] = [:]
        for (layer, layerImages) in images.sorted(by: { $0.key < $1.key }) {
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
        return images.mapValues { layerImages in
            layerImages.compactMapValues { textures[ImageTextureKey(source: $0.source, channels: $0.channels)] }
        }
    }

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
        for case let .image(argument) in binding.slots where textures[argument] == nil {
            throw MaterialStackRendererError.imageMissing(argument: argument)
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

    /// Encodes the layers in `indices` in order. The first reads `source`, the last writes `destination`, and the
    /// layers between alternate between the scratch textures.
    func encodeLayers(
        _ indices: Range<Int>,
        from source: MTLTexture,
        to destination: MTLTexture,
        into commandBuffer: MTLCommandBuffer,
        resources: FrameResources
    ) {
        var input = source
        for index in indices {
            let compiledLayer = compiled[index]
            let writesDestination = index == indices.upperBound - 1
            let output = writesDestination ? destination : resources.scratch[(index - indices.lowerBound) % 2]
            encode(
                compiledLayer,
                into: commandBuffer,
                output: output,
                textures: slotTextures(of: compiledLayer, input: input, resources: resources),
                inputs: resources.inputs
            )
            input = output
        }
    }

    func slotTextures(
        of compiledLayer: CompiledLayer,
        input: MTLTexture,
        resources: FrameResources
    ) -> [(MTLTexture, MTLSamplerState)] {
        let context = resources.context
        let binding = compiledLayer.binding
        let floatSamplers = binding.shaderFiltered.map { $0 ? context.nearestClamp : context.linearClamp }
        return binding.slots.enumerated().compactMap { slot, source -> (MTLTexture, MTLSamplerState)? in
            switch source {
            case .base:
                (resources.base, context.linearClamp)
            case .input:
                (input, floatSamplers[slot])
            case .noise:
                (resources.noise, context.nearestRepeat)
            case let .image(argument):
                compiledLayer.images[argument].map { ($0, floatSamplers[slot]) }
            }
        }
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
        pass.colorAttachments[0].loadAction = compiledLayer.loadAction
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
        if hasDrawnBase {
            hasDrawnBase = false
        }
        let pass = MTLRenderPassDescriptor()
        pass.colorAttachments[0].texture = target
        pass.colorAttachments[0].loadAction = .clear
        pass.colorAttachments[0].clearColor = MTLClearColorMake(0, 0, 0, 0)
        pass.colorAttachments[0].storeAction = .store
        commandBuffer.makeRenderCommandEncoder(descriptor: pass)?.endEncoding()
    }

    func markBaseDrawnWhenCompleted(_ commandBuffer: MTLCommandBuffer) {
        guard !hasDrawnBase else { return }
        let revision = baseRevision
        commandBuffer.addCompletedHandler { [weak self] completedBuffer in
            guard completedBuffer.status == .completed else { return }
            Task { @MainActor in
                guard let self, self.hasBase, self.baseRevision == revision else { return }
                self.hasDrawnBase = true
            }
        }
    }

    /// The leading static layers are drawn once per Base and target size. A stack with no static layers, or only
    /// static layers, draws every layer each frame.
    var cachesStaticLayers: Bool {
        staticLayerCount > 0 && staticLayerCount < layers.count
    }

    /// A cached frame runs two runs of layers one after the other, so it needs as many as the longer run.
    var scratchCount: Int {
        guard cachesStaticLayers else { return min(layers.count - 1, 2) }
        return min(max(staticLayerCount, layers.count - staticLayerCount) - 1, 2)
    }

    func scratchTextures(matching target: MTLTexture, context: GPUContextProtocol) -> [MTLTexture]? {
        if let scratchSize, scratchSize.width == target.width, scratchSize.height == target.height {
            return scratch
        }
        guard let textures = try? context.scratchTextures(
            for: .materials,
            count: scratchCount,
            width: target.width,
            height: target.height
        ) else { return nil }
        scratch = textures
        scratchSize = (target.width, target.height)
        return textures
    }

    /// Returns the static image sized to `target`. A new texture invalidates what the old one held.
    func staticImageTexture(matching target: MTLTexture, context: GPUContextProtocol) -> MTLTexture? {
        if let staticImage, staticImage.width == target.width, staticImage.height == target.height {
            return staticImage
        }
        let descriptor = MTLTextureDescriptor.texture2DDescriptor(
            pixelFormat: .rgba32Float,
            width: target.width,
            height: target.height,
            mipmapped: false
        )
        descriptor.usage = [.renderTarget, .shaderRead]
        descriptor.storageMode = .private
        staticImage = context.device.makeTexture(descriptor: descriptor)
        staticImageBaseRevision = nil
        return staticImage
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
