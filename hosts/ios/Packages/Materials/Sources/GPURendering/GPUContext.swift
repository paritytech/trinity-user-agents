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

extension GPUVertexLayout {
    var vertexDescriptor: MTLVertexDescriptor {
        let descriptor = MTLVertexDescriptor()
        switch self {
        case .float2Position:
            descriptor.attributes[0].format = .float2
            descriptor.attributes[0].bufferIndex = 0
            descriptor.attributes[0].offset = 0
            descriptor.layouts[0].stride = MemoryLayout<SIMD2<Float>>.stride
        }
        return descriptor
    }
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

/// A compiled pipeline and which textures its fragment function reads. Pipeline states are immutable.
public struct GPUPipeline: @unchecked Sendable {
    public let state: MTLRenderPipelineState
    /// Nil when Metal reported no bindings.
    private let fragmentTextures: Set<Int>?

    init(state: MTLRenderPipelineState, reflection: MTLRenderPipelineReflection?) {
        self.state = state
        fragmentTextures = reflection.map { reflection in
            Set(reflection.fragmentBindings.filter { $0.type == .texture && $0.isUsed }.map(\.index))
        }
    }

    /// False only when the compiled fragment function never reads the texture at `index`.
    public func readsFragmentTexture(at index: Int) -> Bool {
        fragmentTextures?.contains(index) ?? true
    }
}

public enum GPUContextError: Error, Equatable {
    case noDevice
    case resourceUnavailable(String)
    case libraryFailed(function: String, reason: String)
    case functionMissing(String)
    case pipelineFailed(reason: String)
    case bitmapUnavailable
    case textureSizeUnsupported(width: Int, height: Int)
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
    func pipeline(_ description: GPUPipelineDescription) async throws -> GPUPipeline

    /// Compiles the Base colour conversion, so the first Base does not compile it on the caller's thread.
    func prepareBaseConversion() async throws

    /// An 8-bit BGRA texture holding straight (unpremultiplied) alpha. `draw` paints into a Display P3 8-bit bitmap of
    /// that size, which the GPU reads and converts to sRGB. The conversion is committed on the `.materials` queue and
    /// not waited for, so only work on that queue is ordered after it.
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
    private let pipelines = OSAllocatedUnfairLock(initialState: [GPUPipelineDescription: Task<GPUPipeline, Error>]())
    private let sourceLibraries = OSAllocatedUnfairLock(initialState: [String: Task<CompiledLibrary, Error>]())
    private let libraries = OSAllocatedUnfairLock(uncheckedState: [Bundle: MTLLibrary]())
    private let scratch = OSAllocatedUnfairLock(uncheckedState: [ScratchKey: [WeakBox<MTLTexture>]]())
    let displayP3ToSRGBPipeline = OSAllocatedUnfairLock<MTLRenderPipelineState?>(uncheckedState: nil)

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

    public func pipeline(_ description: GPUPipelineDescription) async throws -> GPUPipeline {
        let compile = pipelines.withLock { pipelines in
            if let existing = pipelines[description] { return existing }
            let task = Task.detached { try await self.compile(description) }
            pipelines[description] = task
            return task
        }
        return try await compile.value
    }

    public func texture(width: Int, height: Int, draw: (CGContext) -> Void) throws -> MTLTexture {
        let sides = 1 ... Self.maximumTextureSide
        guard sides.contains(width), sides.contains(height) else {
            throw GPUContextError.textureSizeUnsupported(width: width, height: height)
        }
        let source = try premultipliedTexture(width: width, height: height, draw: draw)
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
        let values = try image.floatChannels(kept)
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
    /// The widest and tallest 2D texture every GPU that runs iOS 17 allows. Apple's Metal feature set tables list
    /// 16,384 px for the Apple3 family (A9) and every later one up to Apple9, and more above that:
    /// https://developer.apple.com/metal/Metal-Feature-Set-Tables.pdf
    static let maximumTextureSide = 16_384

    /// What `draw` paints into an 8-bit premultiplied BGRA Display P3 bitmap over `data`, cleared first.
    static func baseBitmap(
        width: Int,
        height: Int,
        data: UnsafeMutableRawPointer?,
        bytesPerRow: Int,
        draw: (CGContext) -> Void
    ) throws -> CGContext {
        guard
            let displayP3 = CGColorSpace(name: CGColorSpace.displayP3),
            let bitmap = CGContext(
                data: data,
                width: width,
                height: height,
                bitsPerComponent: 8,
                bytesPerRow: bytesPerRow,
                space: displayP3,
                bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue
            )
        else { throw GPUContextError.bitmapUnavailable }
        bitmap.clear(CGRect(x: 0, y: 0, width: width, height: height))
        draw(bitmap)
        return bitmap
    }

    /// On a device, the GPU reads the bitmap's own buffer with no copy, and rows are padded to the device's
    /// linear texture alignment. On the simulator, the bitmap is copied in once.
    func premultipliedTexture(width: Int, height: Int, draw: (CGContext) -> Void) throws -> MTLTexture {
        // Simulator textures can share storage only with private buffers, which the CPU cannot draw into.
        #if targetEnvironment(simulator)
            let bitmap = try Self.baseBitmap(
                width: width,
                height: height,
                data: nil,
                bytesPerRow: width * 4,
                draw: draw
            )
            guard let pixels = bitmap.data else { throw GPUContextError.bitmapUnavailable }
            let texture = try makeTexture(pixelFormat: .bgra8Unorm, width: width, height: height)
            withExtendedLifetime(bitmap) {
                texture.replace(
                    region: MTLRegionMake2D(0, 0, width, height),
                    mipmapLevel: 0,
                    withBytes: pixels,
                    bytesPerRow: bitmap.bytesPerRow
                )
            }
            return texture
        #else
            let alignment = device.minimumLinearTextureAlignment(for: .bgra8Unorm)
            let bytesPerRow = (width * 4 + alignment - 1) / alignment * alignment
            guard let buffer = device.makeBuffer(length: bytesPerRow * height, options: .storageModeShared) else {
                throw GPUContextError.resourceUnavailable("base buffer")
            }
            _ = try Self.baseBitmap(
                width: width,
                height: height,
                data: buffer.contents(),
                bytesPerRow: bytesPerRow,
                draw: draw
            )
            let descriptor = MTLTextureDescriptor.texture2DDescriptor(
                pixelFormat: .bgra8Unorm,
                width: width,
                height: height,
                mipmapped: false
            )
            descriptor.storageMode = .shared
            descriptor.usage = .shaderRead
            guard let view = buffer.makeTexture(descriptor: descriptor, offset: 0, bytesPerRow: bytesPerRow) else {
                throw GPUContextError.resourceUnavailable("base texture")
            }
            return view
        #endif
    }

    func compile(_ description: GPUPipelineDescription) async throws -> GPUPipeline {
        let pipeline = MTLRenderPipelineDescriptor()
        pipeline.vertexFunction = try await function(description.vertexFunction, source: description.vertexSource)
        pipeline.fragmentFunction = try await function(
            description.fragmentFunction,
            source: description.fragmentSource
        )
        pipeline.vertexDescriptor = description.vertexLayout.vertexDescriptor
        pipeline.colorAttachments[0].pixelFormat = description.pixelFormat
        description.blending.configure(pipeline.colorAttachments[0])
        do {
            let (state, reflection) = try await device.makeRenderPipelineState(
                descriptor: pipeline,
                options: .bindingInfo
            )
            return GPUPipeline(state: state, reflection: reflection)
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

    func makeTexture(
        pixelFormat: MTLPixelFormat,
        width: Int,
        height: Int,
        usage: MTLTextureUsage = .shaderRead,
        storageMode: MTLStorageMode = .shared
    ) throws -> MTLTexture {
        let descriptor = MTLTextureDescriptor.texture2DDescriptor(
            pixelFormat: pixelFormat,
            width: width,
            height: height,
            mipmapped: false
        )
        descriptor.usage = usage
        descriptor.storageMode = storageMode
        guard let texture = device.makeTexture(descriptor: descriptor) else {
            throw GPUContextError.resourceUnavailable("texture")
        }
        return texture
    }

    func makeScratchTexture(width: Int, height: Int) throws -> MTLTexture {
        try makeTexture(
            pixelFormat: .rgba32Float,
            width: width,
            height: height,
            usage: [.renderTarget, .shaderRead],
            storageMode: .private
        )
    }
}
