import Accelerate
import CoreGraphics
import Foundation
import FoundationExt
import Metal
import os

/// A group of renderers that share one command queue, so one family's work never waits behind another's.
public enum GPURendererFamily: CaseIterable, Sendable {
    case materials
    case coinage
}

/// How the vertices of a pipeline are laid out.
public enum GPUVertexLayout: Hashable, Sendable {
    /// One `float2` position, attribute 0, read from vertex buffer 0.
    case float2Position
}

/// How a colour attachment combines what a pipeline writes with what the target already holds.
public enum GPUBlending: Hashable, Sendable {
    /// Writes replace what the target holds.
    case none
    /// Straight-alpha source over the target. Over a cleared target it stores premultiplied colour.
    case sourceOver
}

extension GPUBlending {
    func configure(_ attachment: MTLRenderPipelineColorAttachmentDescriptor) {
        switch self {
        case .none:
            break
        case .sourceOver:
            attachment.isBlendingEnabled = true
            attachment.sourceRGBBlendFactor = .sourceAlpha
            attachment.destinationRGBBlendFactor = .oneMinusSourceAlpha
            attachment.rgbBlendOperation = .add
            attachment.sourceAlphaBlendFactor = .one
            attachment.destinationAlphaBlendFactor = .oneMinusSourceAlpha
            attachment.alphaBlendOperation = .add
        }
    }
}

/// What a render pipeline is built from. Pipelines are cached for the session by this whole value.
public struct GPUPipelineDescription: Hashable, Sendable {
    public let vertexSource: String
    public let vertexFunction: String
    public let fragmentSource: String
    public let fragmentFunction: String
    public let pixelFormat: MTLPixelFormat
    public let vertexLayout: GPUVertexLayout
    public let blending: GPUBlending

    public init(
        vertexSource: String,
        vertexFunction: String,
        fragmentSource: String,
        fragmentFunction: String,
        pixelFormat: MTLPixelFormat,
        vertexLayout: GPUVertexLayout,
        blending: GPUBlending = .none
    ) {
        self.vertexSource = vertexSource
        self.vertexFunction = vertexFunction
        self.fragmentSource = fragmentSource
        self.fragmentFunction = fragmentFunction
        self.pixelFormat = pixelFormat
        self.vertexLayout = vertexLayout
        self.blending = blending
    }
}

public enum GPUContextError: Error, Equatable {
    case noDevice
    case resourceUnavailable(String)
    case libraryFailed(function: String, reason: String)
    case functionMissing(String)
    case pipelineFailed(reason: String)
    case bitmapUnavailable
    case unpremultiplyFailed(code: vImage_Error)
    case byteCountMismatch(expected: Int, actual: Int)
}

/// The app's one Metal device and what renderers share on it.
public protocol GPUContextProtocol: AnyObject, Sendable {
    var device: MTLDevice { get }
    /// Linear filtering with clamped edges.
    var linearClamp: MTLSamplerState { get }
    /// Nearest filtering, repeated.
    var nearestRepeat: MTLSamplerState { get }
    /// Nearest filtering with clamped edges, for textures the shader filters itself.
    var nearestClamp: MTLSamplerState { get }

    func queue(for family: GPURendererFamily) -> MTLCommandQueue

    /// The bundle's default Metal library, loaded once per bundle for the session.
    func defaultLibrary(bundle: Bundle) throws -> MTLLibrary

    /// Compiles off the main thread, once per description for the session.
    func pipeline(_ description: GPUPipelineDescription) async throws -> MTLRenderPipelineState

    /// An 8-bit BGRA texture holding straight (unpremultiplied) alpha, drawn through an 8-bit sRGB bitmap first.
    func texture(from image: CGImage) throws -> MTLTexture

    /// An 8-bit BGRA texture holding straight (unpremultiplied) alpha, of what `draw` paints into an 8-bit sRGB
    /// bitmap of that size.
    func texture(width: Int, height: Int, draw: (CGContext) -> Void) throws -> MTLTexture

    /// A single-channel 8-bit texture holding `bytes`, row after row.
    func texture(r8 bytes: Data, width: Int, height: Int) throws -> MTLTexture

    /// A 32-bit float texture of `r32Float`, `rg32Float` or `rgba32Float`, the smallest holding `channels`, with the
    /// image's own RGBA values from 0 to 1, alpha not premultiplied.
    func texture(floatChannels channels: Int, from image: CGImage) throws -> MTLTexture

    /// `rgba32Float` render targets a renderer of `family` draws into and reads back within one frame.
    /// Renderers of one family and size share them, so nothing may be kept in them between frames.
    /// They are freed once the last holder lets go.
    func scratchTextures(for family: GPURendererFamily, count: Int, width: Int, height: Int) throws -> [MTLTexture]
}

public final class GPUContext: GPUContextProtocol, @unchecked Sendable {
    /// Nil only on a device without a Metal GPU.
    public static let shared: GPUContext? = try? GPUContext()

    public let device: MTLDevice
    public let linearClamp: MTLSamplerState
    public let nearestRepeat: MTLSamplerState
    public let nearestClamp: MTLSamplerState

    private let materialsQueue: MTLCommandQueue
    private let coinageQueue: MTLCommandQueue
    private let pipelines = OSAllocatedUnfairLock(initialState: [GPUPipelineDescription: Task<Pipeline, Error>]())
    private let sourceLibraries = OSAllocatedUnfairLock(initialState: [String: Task<CompiledLibrary, Error>]())
    private let libraries = OSAllocatedUnfairLock(uncheckedState: [Bundle: MTLLibrary]())
    private let scratch = OSAllocatedUnfairLock(uncheckedState: [ScratchKey: [WeakBox<MTLTexture>]]())
    private let displayP3ToSRGBPipeline = OSAllocatedUnfairLock<MTLRenderPipelineState?>(uncheckedState: nil)

    init() throws {
        guard let device = MTLCreateSystemDefaultDevice() else { throw GPUContextError.noDevice }
        self.device = device
        linearClamp = try Self.makeSampler(device: device, filter: .linear, address: .clampToEdge)
        nearestRepeat = try Self.makeSampler(device: device, filter: .nearest, address: .repeat)
        nearestClamp = try Self.makeSampler(device: device, filter: .nearest, address: .clampToEdge)
        materialsQueue = try Self.makeQueue(device: device)
        coinageQueue = try Self.makeQueue(device: device)
    }

    public func queue(for family: GPURendererFamily) -> MTLCommandQueue {
        switch family {
        case .materials:
            materialsQueue
        case .coinage:
            coinageQueue
        }
    }

    public func defaultLibrary(bundle: Bundle) throws -> MTLLibrary {
        try libraries.withLockUnchecked { libraries in
            if let cached = libraries[bundle] { return cached }
            guard let library = try? device.makeDefaultLibrary(bundle: bundle) else {
                throw GPUContextError.resourceUnavailable("default library")
            }

            libraries[bundle] = library
            return library
        }
    }

    public func pipeline(_ description: GPUPipelineDescription) async throws -> MTLRenderPipelineState {
        let compile = pipelines.withLock { pipelines in
            if let existing = pipelines[description] { return existing }
            let task = Task.detached { try await self.compile(description) }
            pipelines[description] = task
            return task
        }
        return try await compile.value.state
    }

    public func texture(from image: CGImage) throws -> MTLTexture {
        try texture(width: image.width, height: image.height) { bitmap in
            bitmap.draw(image, in: CGRect(x: 0, y: 0, width: image.width, height: image.height))
        }
    }

    public func texture(width: Int, height: Int, draw: (CGContext) -> Void) throws -> MTLTexture {
        guard let displayP3 = CGColorSpace(name: CGColorSpace.displayP3) else {
            throw GPUContextError.bitmapUnavailable
        }
        let bytes = try Self.straightBGRA(width: width, height: height, colorSpace: displayP3, draw: draw)
        let source = try makeTexture(pixelFormat: .bgra8Unorm, width: width, height: height)
        bytes.withUnsafeBytes { buffer in
            guard let base = buffer.baseAddress else { return }
            source.replace(
                region: MTLRegionMake2D(0, 0, width, height),
                mipmapLevel: 0,
                withBytes: base,
                bytesPerRow: width * 4
            )
        }
        let texture = try makeTexture(
            pixelFormat: .bgra8Unorm,
            width: width,
            height: height,
            usage: [.shaderRead, .renderTarget]
        )
        try convertToSRGB(source, into: texture)
        return texture
    }

    public func texture(r8 bytes: Data, width: Int, height: Int) throws -> MTLTexture {
        guard bytes.count == width * height else {
            throw GPUContextError.byteCountMismatch(expected: width * height, actual: bytes.count)
        }
        let texture = try makeTexture(pixelFormat: .r8Unorm, width: width, height: height)
        bytes.withUnsafeBytes { buffer in
            guard let base = buffer.baseAddress else { return }
            texture.replace(
                region: MTLRegionMake2D(0, 0, width, height),
                mipmapLevel: 0,
                withBytes: base,
                bytesPerRow: width
            )
        }
        return texture
    }

    public func texture(floatChannels channels: Int, from image: CGImage) throws -> MTLTexture {
        let (pixelFormat, kept) = Self.floatFormat(channels: channels)
        let values = try Self.floatChannels(kept, from: image)
        let texture = try makeTexture(pixelFormat: pixelFormat, width: image.width, height: image.height)
        values.withUnsafeBytes { buffer in
            guard let base = buffer.baseAddress else { return }
            texture.replace(
                region: MTLRegionMake2D(0, 0, image.width, image.height),
                mipmapLevel: 0,
                withBytes: base,
                bytesPerRow: image.width * kept * MemoryLayout<Float>.stride
            )
        }
        return texture
    }

    public func scratchTextures(
        for family: GPURendererFamily,
        count: Int,
        width: Int,
        height: Int
    ) throws -> [MTLTexture] {
        guard count > 0 else { return [] }
        let key = ScratchKey(family: family, width: width, height: height)
        return try scratch.withLockUnchecked { boxesByKey in
            boxesByKey = boxesByKey.filter { _, boxes in boxes.contains { $0.value != nil } }
            var textures = boxesByKey[key, default: []].compactMap(\.value)
            while textures.count < count {
                try textures.append(makeScratchTexture(width: width, height: height))
            }
            boxesByKey[key] = textures.map(WeakBox.init)
            return Array(textures.prefix(count))
        }
    }
}

extension GPUContext {
    /// Straight-alpha BGRA bytes of what `draw` paints into an 8-bit bitmap of that size in `colorSpace`.
    static func straightBGRA(
        width: Int,
        height: Int,
        colorSpace: CGColorSpace,
        draw: (CGContext) -> Void
    ) throws -> [UInt8] {
        let bytesPerRow = width * 4
        guard
            let bitmap = CGContext(
                data: nil,
                width: width,
                height: height,
                bitsPerComponent: 8,
                bytesPerRow: bytesPerRow,
                space: colorSpace,
                bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue
            ),
            let pixels = bitmap.data
        else { throw GPUContextError.bitmapUnavailable }
        bitmap.clear(CGRect(x: 0, y: 0, width: width, height: height))
        draw(bitmap)

        return try withExtendedLifetime(bitmap) {
            try Self.unpremultiply(pixels, width: width, height: height, bytesPerRow: bytesPerRow)
            return Array(UnsafeRawBufferPointer(start: pixels, count: width * height * 4))
        }
    }

    /// The first `kept` channels of every pixel of `image`, as floats from 0 to 1.
    static func floatChannels(_ kept: Int, from image: CGImage) throws -> [Float] {
        try image.withFloatRGBA { rgba in
            Self.keptFloats(of: rgba, width: image.width, height: image.height, kept: kept)
        }
    }
}

/// Carries a compiled pipeline out of the task that built it. Pipeline states are immutable.
private struct Pipeline: @unchecked Sendable {
    let state: MTLRenderPipelineState
}

/// Carries a compiled library out of the task that built it. Libraries are immutable.
private struct CompiledLibrary: @unchecked Sendable {
    let library: MTLLibrary
}

private struct ScratchKey: Hashable {
    let family: GPURendererFamily
    let width: Int
    let height: Int
}

private extension GPUContext {
    func compile(_ description: GPUPipelineDescription) async throws -> Pipeline {
        let pipeline = MTLRenderPipelineDescriptor()
        pipeline.vertexFunction = try await function(description.vertexFunction, source: description.vertexSource)
        pipeline.fragmentFunction = try await function(
            description.fragmentFunction,
            source: description.fragmentSource
        )
        pipeline.vertexDescriptor = Self.vertexDescriptor(description.vertexLayout)
        pipeline.colorAttachments[0].pixelFormat = description.pixelFormat
        description.blending.configure(pipeline.colorAttachments[0])
        do {
            return try await Pipeline(state: device.makeRenderPipelineState(descriptor: pipeline))
        } catch {
            throw GPUContextError.pipelineFailed(reason: "\(error)")
        }
    }

    func function(_ name: String, source: String) async throws -> MTLFunction {
        let device = device
        let compile = sourceLibraries.withLock { libraries in
            if let existing = libraries[source] { return existing }
            let task = Task.detached {
                let options = MTLCompileOptions()
                options.languageVersion = .version3_1
                return try await CompiledLibrary(library: device.makeLibrary(source: source, options: options))
            }
            libraries[source] = task
            return task
        }
        let library: MTLLibrary
        do {
            library = try await compile.value.library
        } catch {
            throw GPUContextError.libraryFailed(function: name, reason: "\(error)")
        }
        guard let function = library.makeFunction(name: name) else {
            throw GPUContextError.functionMissing(name)
        }
        return function
    }

    static func vertexDescriptor(_ layout: GPUVertexLayout) -> MTLVertexDescriptor {
        let descriptor = MTLVertexDescriptor()
        switch layout {
        case .float2Position:
            descriptor.attributes[0].format = .float2
            descriptor.attributes[0].bufferIndex = 0
            descriptor.attributes[0].offset = 0
            descriptor.layouts[0].stride = MemoryLayout<SIMD2<Float>>.stride
        }
        return descriptor
    }

    static func makeQueue(device: MTLDevice) throws -> MTLCommandQueue {
        guard let queue = device.makeCommandQueue() else {
            throw GPUContextError.resourceUnavailable("command queue")
        }
        return queue
    }

    static func makeSampler(
        device: MTLDevice,
        filter: MTLSamplerMinMagFilter,
        address: MTLSamplerAddressMode
    ) throws -> MTLSamplerState {
        let descriptor = MTLSamplerDescriptor()
        descriptor.minFilter = filter
        descriptor.magFilter = filter
        descriptor.sAddressMode = address
        descriptor.tAddressMode = address
        guard let sampler = device.makeSamplerState(descriptor: descriptor) else {
            throw GPUContextError.resourceUnavailable("sampler")
        }
        return sampler
    }

    /// The format and the channels it keeps of each RGBA pixel.
    static func floatFormat(channels: Int) -> (MTLPixelFormat, Int) {
        switch channels {
        case ...1:
            (.r32Float, 1)
        case 2:
            (.rg32Float, 2)
        default:
            (.rgba32Float, 4)
        }
    }

    /// The first `kept` floats of every RGBA pixel, row after row with no padding.
    static func keptFloats(of rgba: vImage_Buffer, width: Int, height: Int, kept: Int) -> [Float] {
        var values = [Float](repeating: 0, count: width * height * kept)
        values.withUnsafeMutableBufferPointer { output in
            for row in 0 ..< height {
                let input = rgba.data.advanced(by: row * rgba.rowBytes).assumingMemoryBound(to: Float.self)
                for column in 0 ..< width {
                    for channel in 0 ..< kept {
                        output[(row * width + column) * kept + channel] = input[column * 4 + channel]
                    }
                }
            }
        }
        return values
    }

    /// The BGRA variant is a C macro that Swift cannot call; the RGBA variant also reads alpha from byte 3,
    /// so it unpremultiplies BGRA the same way.
    static func unpremultiply(
        _ pixels: UnsafeMutableRawPointer,
        width: Int,
        height: Int,
        bytesPerRow: Int
    ) throws {
        var buffer = vImage_Buffer(
            data: pixels,
            height: vImagePixelCount(height),
            width: vImagePixelCount(width),
            rowBytes: bytesPerRow
        )
        let status = vImageUnpremultiplyData_RGBA8888(&buffer, &buffer, vImage_Flags(kvImageNoFlags))
        guard status == kvImageNoError else { throw GPUContextError.unpremultiplyFailed(code: status) }
    }

    func makeTexture(
        pixelFormat: MTLPixelFormat,
        width: Int,
        height: Int,
        usage: MTLTextureUsage = .shaderRead
    ) throws -> MTLTexture {
        let descriptor = MTLTextureDescriptor.texture2DDescriptor(
            pixelFormat: pixelFormat,
            width: width,
            height: height,
            mipmapped: false
        )
        descriptor.usage = usage
        guard let texture = device.makeTexture(descriptor: descriptor) else {
            throw GPUContextError.resourceUnavailable("texture")
        }
        return texture
    }

    /// The screen is Display P3, so a Base drawn in its space skips Core Graphics' per-pixel conversion. This pass
    /// converts those bytes to the sRGB the materials expect, on the materials queue so every frame reads it after.
    func convertToSRGB(_ source: MTLTexture, into destination: MTLTexture) throws {
        let pipeline = try displayP3ToSRGBPipelineState()
        guard let commandBuffer = queue(for: .materials).makeCommandBuffer() else {
            throw GPUContextError.resourceUnavailable("command buffer")
        }
        let pass = MTLRenderPassDescriptor()
        pass.colorAttachments[0].texture = destination
        pass.colorAttachments[0].loadAction = .dontCare
        pass.colorAttachments[0].storeAction = .store
        guard let encoder = commandBuffer.makeRenderCommandEncoder(descriptor: pass) else {
            throw GPUContextError.resourceUnavailable("render encoder")
        }
        encoder.setRenderPipelineState(pipeline)
        encoder.setFragmentTexture(source, index: 0)
        encoder.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 3)
        encoder.endEncoding()
        commandBuffer.commit()
    }

    /// Compiled on first use. A pipeline is needed synchronously by `texture(width:height:draw:)`, so this cannot await
    /// the async pipeline cache.
    func displayP3ToSRGBPipelineState() throws -> MTLRenderPipelineState {
        try displayP3ToSRGBPipeline.withLockUnchecked { cached in
            if let cached { return cached }
            let options = MTLCompileOptions()
            options.languageVersion = .version3_1
            let library: MTLLibrary
            do {
                library = try device.makeLibrary(source: Self.displayP3ToSRGBSource, options: options)
            } catch {
                throw GPUContextError.libraryFailed(function: "displayP3_to_sRGB", reason: "\(error)")
            }
            guard
                let vertexFunction = library.makeFunction(name: "displayP3_to_sRGB_vertex"),
                let fragmentFunction = library.makeFunction(name: "displayP3_to_sRGB_fragment")
            else { throw GPUContextError.functionMissing("displayP3_to_sRGB") }
            let descriptor = MTLRenderPipelineDescriptor()
            descriptor.vertexFunction = vertexFunction
            descriptor.fragmentFunction = fragmentFunction
            descriptor.colorAttachments[0].pixelFormat = .bgra8Unorm
            do {
                let state = try device.makeRenderPipelineState(descriptor: descriptor)
                cached = state
                return state
            } catch {
                throw GPUContextError.pipelineFailed(reason: "\(error)")
            }
        }
    }

    static let displayP3ToSRGBSource = """
    #include <metal_stdlib>
    using namespace metal;

    vertex float4 displayP3_to_sRGB_vertex(uint vertexID [[vertex_id]]) {
        uint2 corner = uint2((vertexID << 1) & 2, vertexID & 2);
        return float4(float2(corner) * 2.0 - 1.0, 0.0, 1.0);
    }

    float3 decodeSRGB(float3 c) {
        return select(pow((c + 0.055) / 1.055, float3(2.4)), c / 12.92, c <= 0.04045);
    }

    float3 encodeSRGB(float3 c) {
        return select(1.055 * pow(c, float3(1.0 / 2.4)) - 0.055, 12.92 * c, c <= 0.0031308);
    }

    fragment float4 displayP3_to_sRGB_fragment(float4 position [[position]],
                                               texture2d<float> source [[texture(0)]]) {
        float4 texel = source.read(uint2(position.xy));
        float3 linearP3 = decodeSRGB(texel.rgb);
        float3 linearSRGB = float3(
            1.2249401 * linearP3.r - 0.2249404 * linearP3.g,
            -0.0420569 * linearP3.r + 1.0420571 * linearP3.g,
            -0.0196376 * linearP3.r - 0.0786361 * linearP3.g + 1.0982735 * linearP3.b
        );
        return float4(encodeSRGB(saturate(linearSRGB)), texel.a);
    }
    """

    func makeScratchTexture(width: Int, height: Int) throws -> MTLTexture {
        let descriptor = MTLTextureDescriptor.texture2DDescriptor(
            pixelFormat: .rgba32Float,
            width: width,
            height: height,
            mipmapped: false
        )
        descriptor.usage = [.renderTarget, .shaderRead]
        descriptor.storageMode = .private
        guard let texture = device.makeTexture(descriptor: descriptor) else {
            throw GPUContextError.resourceUnavailable("texture")
        }
        return texture
    }
}

private extension CGImage {
    /// Calls `body` with the image as 32-bit float RGBA, four floats a pixel. The buffer is freed when `body` returns.
    func withFloatRGBA<Output>(_ body: (vImage_Buffer) throws -> Output) throws -> Output {
        let bitmapInfo = CGBitmapInfo(rawValue: CGImageAlphaInfo.last.rawValue)
            .union(.floatComponents)
            .union(.byteOrder32Little)
        guard
            let colorSpace = CGColorSpace(name: CGColorSpace.sRGB),
            var format = vImage_CGImageFormat(
                bitsPerComponent: 32,
                bitsPerPixel: 128,
                colorSpace: colorSpace,
                bitmapInfo: bitmapInfo
            )
        else { throw GPUContextError.bitmapUnavailable }
        var buffer = vImage_Buffer()
        guard vImageBuffer_InitWithCGImage(&buffer, &format, nil, self, vImage_Flags(kvImageNoFlags)) == kvImageNoError
        else { throw GPUContextError.bitmapUnavailable }
        defer { free(buffer.data) }
        return try body(buffer)
    }
}
