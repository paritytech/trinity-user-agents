import CoreGraphics
import Foundation
import GPURendering
import Metal
import Observation
import QuartzCore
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
    /// Moves on each new Base and each touch change and never repeats, so the surface redraws on every one of them.
    private(set) var drawRevision = 0
    /// Whether a Base is held. Until one is, the renderer draws nothing over its node. Out of every window it is kept.
    private(set) var hasBase = false
    /// The node key the current Base was taken for, so a node that appears again with the same key takes no new one.
    @ObservationIgnored var baseKey: BaseKey?
    /// Whether the surface shows a frame drawn from a Base. Until it does the node's children stay visible; a Base that
    /// replaces a live one keeps it, because the frame before still covers the node.
    private(set) var hasDrawnBase = false
    /// The enclosing Touch node, which the touch arguments and the trail read. Nil outside one, which reads them at
    /// rest. The core guards it with a lock, so frames may read it off the main actor.
    @ObservationIgnored public var touch: (any NativeTouchAreaProtocol)?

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
    @ObservationIgnored var trail: UploadedTrail?
    /// What the trail slot reads while no trail is bound: no cell marked.
    @ObservationIgnored var clearedTrail: MTLTexture?
    let readsTrail: Bool
    /// Where `Elapsed` counts from. Nil until the first frame after the renderer was made or restarted.
    @ObservationIgnored var elapsedOrigin: CFTimeInterval?

    /// Under Reduce Motion elapsed and replay read an hour, so an entry animation shows its end.
    static let reducedMotionElapsed: Float = 3_600

    /// Whether at least one surface shows this renderer in a window.
    var isInWindow: Bool { surfacesInWindow > 0 }

    /// Whether any compiled layer reads the node's children.
    var readsBase: Bool { compiled.contains(where: \.readsBase) }

    /// The textures the renderer holds while its node is out of every window.
    var keptTextures: [MTLTexture] {
        [base, noise].compactMap { $0 } + compiled.flatMap(\.images.values)
    }

    /// Redraws the surface for a new touch area, a dropped one or a new sample.
    func markTouchChanged() {
        drawRevision += 1
    }

    /// `images` holds the texture of every image argument of `layers`.
    init(layers: [ReadyLayer], noiseSeed: UInt32, images: MaterialImages, noiseCache: MaterialNoiseCache) {
        self.layers = layers
        self.noiseSeed = noiseSeed
        self.images = images
        self.noiseCache = noiseCache
        wantsTime = layers.contains { $0.shader.readsTime || $0.readsTouchClock }
        wantsMotion = layers.contains { $0.shader.readsMotion }
        readsTrail = layers.contains(where: \.readsTrail)
        staticLayerCount = layers.prefix(while: { layer in
            !layer.shader.readsTime && !layer.shader.readsMotion && !layer.readsTouch
        }).count
    }

    /// Compiles the layers, and runs only once because success hands them the images.
    public func prepare(context: GPUContextProtocol) async throws {
        let layers = layers
        let layerTextures = images
        try await context.prepareBaseConversion()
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
        if readsTrail {
            clearedTrail = try context.texture(r8: Data([0]), width: 1, height: 1)
        }
        compiled = compiledLayers
        images = [:]
        compileMilliseconds = milliseconds
        self.context = context
    }

    @MainActor
    func setBase(width: Int, height: Int, draw: (CGContext) -> Void) throws {
        try installBase(makeBaseTexture(width: width, height: height, draw: draw))
    }

    /// Takes the Base from the live `view`, which must be in a window. It draws the view's last committed state
    /// without forcing a commit. The scheduler takes it on the second display frame after the request, by which time
    /// the node's settled children are committed. The Base grows by `bleed` points on every side, clear around the
    /// view. Layers that never read it get one clear pixel instead, which costs no snapshot and still fills the slot.
    @MainActor
    func setBase(snapshotOf view: UIView, size: CGSize, bleed: CGFloat = 0, scale: CGFloat) throws {
        guard view.window != nil else { throw MaterialStackRendererError.snapshotUnavailable }
        guard readsBase else {
            try setBase(width: 1, height: 1) { _ in }
            return
        }
        try setBase(size: size, bleed: bleed, scale: scale) { nodeBounds in
            view.drawHierarchy(in: nodeBounds, afterScreenUpdates: false)
        }
    }

    /// Draws a node of `size` upright into a Base grown by `bleed` points on every side. `draw` gets the node's bounds
    /// inside the Base, and the margin around them stays clear.
    @MainActor
    func setBase(size: CGSize, bleed: CGFloat, scale: CGFloat, drawingNode draw: (CGRect) -> Bool) throws {
        let grown = CGSize(width: size.width + 2 * bleed, height: size.height + 2 * bleed)
        try setBase(size: grown, scale: scale) { bounds in
            draw(bounds.insetBy(dx: bleed, dy: bleed))
        }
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
            hasDrawnBase = false
            scratch = []
            scratchSize = nil
            staticImage = nil
            staticImageBaseRevision = nil
            return
        }
        surfacesInWindow += 1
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
            trail: trailTexture(context: context) ?? clearedTrail,
            context: context,
            inputs: frameInputs(frame: frame, target: target),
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

/// What every layer of one frame reads.
private struct FrameResources {
    let base: MTLTexture
    let noise: MTLTexture
    let trail: MTLTexture?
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
        drawRevision += 1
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
            case .trail:
                resources.trail.map { ($0, context.linearClamp) }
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

extension MaterialFrameInputs {
    init(frame: GPUFrame, target: MTLTexture) {
        let motion = frame.motion.map { MaterialMotion(deviceToWorld: $0.rotationMatrix.deviceToWorldRows) } ?? .still
        self.init(
            time: Float(frame.time),
            tilt: motion.tilt,
            orientation: motion.orientation,
            rotation: motion.rotation,
            resolution: SIMD2(Float(target.width), Float(target.height))
        )
    }
}
