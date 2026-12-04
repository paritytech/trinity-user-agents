import Foundation
import Metal
import SwiftUI
import Testing
@testable import GPURendering

/// Runs on the real GPU. A Material drawn on several cards must compile once, and the base and noise
/// textures must hold exactly what the renderer was given.
@Suite("GPU context", .timeLimit(.minutes(2)))
struct GPUContextTests {
    @Test func pipelinesAreCachedByTheirWholeDescription() async throws {
        let context = try GPUContext()

        let opaque = try await context.pipeline(Self.description())
        let opaqueAgain = try await context.pipeline(Self.description())
        let sourceOver = try await context.pipeline(Self.description(blending: .sourceOver))
        let float = try await context.pipeline(Self.description(pixelFormat: .rgba32Float))
        let floatSourceOver = try await context.pipeline(
            Self.description(pixelFormat: .rgba32Float, blending: .sourceOver)
        )

        #expect(opaque === opaqueAgain)
        #expect(opaque !== sourceOver)
        #expect(opaque !== float)
        #expect(float !== floatSourceOver)
    }

    /// Layers that share a vertex shader and differ only in fragment must each build their own pipeline.
    @Test func descriptionsSharingAVertexSourceBuildWithTheirOwnFragments() async throws {
        let context = try GPUContext()
        let otherFragment = Self.source.replacingOccurrences(of: "float4(1)", with: "float4(0.5)")

        let shared = try await context.pipeline(Self.description())
        let other = try await context.pipeline(Self.description(fragmentSource: otherFragment))

        #expect(shared !== other)
    }

    @Test func aFragmentThatDoesNotCompileThrowsLibraryFailed() async throws {
        let context = try GPUContext()
        let broken = Self.source.replacingOccurrences(of: "float4(1)", with: "float4(")

        let error = try await #require(throws: GPUContextError.self) {
            try await context.pipeline(Self.description(fragmentSource: broken))
        }

        guard case let .libraryFailed(function, _) = error else {
            Issue.record("expected libraryFailed, got \(error)")
            return
        }
        #expect(function == "material_fragment")
    }

    /// Only the failure is checked: the package has no shader library to load, so the identity of a
    /// cached library cannot be asserted here.
    @Test func bundleWithoutADefaultLibraryThrows() throws {
        let context = try GPUContext()

        #expect(throws: GPUContextError.resourceUnavailable("default library")) {
            try context.defaultLibrary(bundle: Bundle(for: TestBundleMarker.self))
        }
    }

    @MainActor
    @Test func imageRendererOutputUploadsAsBGRA8OfItsSize() throws {
        let context = try GPUContext()
        let renderer = ImageRenderer(content: Color.red.frame(width: 30, height: 20))
        renderer.scale = 2
        let image = try #require(renderer.cgImage)

        let texture = try context.texture(from: image)

        #expect(TextureShape(texture) == TextureShape(pixelFormat: .bgra8Unorm, width: 60, height: 40))
    }

    @Test func noiseUploadHoldsItsBytes() throws {
        let context = try GPUContext()
        let bytes = Data((0 ..< 12).map { UInt8($0 * 20) })

        let texture = try context.texture(r8: bytes, width: 4, height: 3)

        var readBack = [UInt8](repeating: 0, count: bytes.count)
        readBack.withUnsafeMutableBytes { buffer in
            guard let base = buffer.baseAddress else { return }
            texture.getBytes(base, bytesPerRow: 4, from: MTLRegionMake2D(0, 0, 4, 3), mipmapLevel: 0)
        }
        #expect(TextureShape(texture) == TextureShape(pixelFormat: .r8Unorm, width: 4, height: 3))
        #expect(Data(readBack) == bytes)
    }

    /// A Material reads an image argument's channels as floats from 0 to 1, in the image's own order.
    @Test func imageArgumentUploadsAsFloatsWithTheChannelsTheShaderReads() throws {
        let context = try GPUContext()
        let image = try Self.image(rgba: [255, 0, 51, 255, 0, 102, 255, 255], width: 2, height: 1)

        let texture = try context.texture(floatChannels: 2, from: image)

        var readBack = [Float](repeating: -1, count: 4)
        readBack.withUnsafeMutableBytes { buffer in
            guard let base = buffer.baseAddress else { return }
            texture.getBytes(base, bytesPerRow: 16, from: MTLRegionMake2D(0, 0, 2, 1), mipmapLevel: 0)
        }
        #expect(TextureShape(texture) == TextureShape(pixelFormat: .rg32Float, width: 2, height: 1))
        #expect(zip(readBack, [1, 0, 0, 0.4]).allSatisfy { abs($0 - $1) < 0.002 })
    }

    /// A Material reads the Base as straight alpha. Premultiplied, a half-transparent red would read as dark red.
    @Test func baseUploadHoldsStraightAlpha() throws {
        let context = try GPUContext()
        let image = try Self.image(rgba: [255, 0, 0, 128], width: 1, height: 1)

        let texture = try context.texture(from: image)

        var readBack = [UInt8](repeating: 0, count: 4)
        readBack.withUnsafeMutableBytes { buffer in
            guard let base = buffer.baseAddress else { return }
            texture.getBytes(base, bytesPerRow: 4, from: MTLRegionMake2D(0, 0, 1, 1), mipmapLevel: 0)
        }
        #expect(readBack == [0, 0, 255, 128])
    }

    @Test func aRendererFamilyAndSizeShareItsScratchTextures() throws {
        let context = try GPUContext()

        let first = try context.scratchTextures(for: .materials, count: 2, width: 8, height: 4)
        let second = try context.scratchTextures(for: .materials, count: 2, width: 8, height: 4)

        #expect(first.count == 2)
        #expect(zip(first, second).allSatisfy { $0 === $1 })
    }

    @Test func aDifferentSizeGetsItsOwnScratchTextures() throws {
        let context = try GPUContext()

        let small = try context.scratchTextures(for: .materials, count: 1, width: 8, height: 4)
        let large = try context.scratchTextures(for: .materials, count: 1, width: 16, height: 4)

        #expect(small[0] !== large[0])
    }

    @Test func noScratchTexturesAreMadeForCountZero() throws {
        let context = try GPUContext()

        let textures = try context.scratchTextures(for: .materials, count: 0, width: 8, height: 4)

        #expect(textures.isEmpty)
    }

    @Test func scratchTexturesAreFreedOnceNoRendererHoldsThem() throws {
        let context = try GPUContext()
        weak var released: MTLTexture?
        try autoreleasepool {
            let textures = try context.scratchTextures(for: .materials, count: 2, width: 8, height: 4)
            released = textures[0]
        }

        #expect(released == nil)
        let again = try context.scratchTextures(for: .materials, count: 2, width: 8, height: 4)
        #expect(again.count == 2)
    }
}

private extension GPUContextTests {
    static func image(rgba bytes: [UInt8], width: Int, height: Int) throws -> CGImage {
        let colorSpace = try #require(CGColorSpace(name: CGColorSpace.sRGB))
        let provider = try #require(CGDataProvider(data: Data(bytes) as CFData))
        return try #require(
            CGImage(
                width: width,
                height: height,
                bitsPerComponent: 8,
                bitsPerPixel: 32,
                bytesPerRow: width * 4,
                space: colorSpace,
                bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.last.rawValue),
                provider: provider,
                decode: nil,
                shouldInterpolate: false,
                intent: .defaultIntent
            )
        )
    }

    static let source = """
    #include <metal_stdlib>
    using namespace metal;

    struct Corner { float2 position [[attribute(0)]]; };
    struct Fragment { float4 position [[position]]; };

    vertex Fragment material_vertex(Corner corner [[stage_in]]) {
        Fragment out;
        out.position = float4(corner.position, 0, 1);
        return out;
    }

    fragment float4 material_fragment(Fragment in [[stage_in]]) {
        return float4(1);
    }
    """

    static func description(
        pixelFormat: MTLPixelFormat = .bgra8Unorm,
        blending: GPUBlending = .none,
        fragmentSource: String = source
    ) -> GPUPipelineDescription {
        GPUPipelineDescription(
            vertexSource: source,
            vertexFunction: "material_vertex",
            fragmentSource: fragmentSource,
            fragmentFunction: "material_fragment",
            pixelFormat: pixelFormat,
            vertexLayout: .float2Position,
            blending: blending
        )
    }
}

private final class TestBundleMarker {}

private struct TextureShape: Equatable {
    let pixelFormat: MTLPixelFormat
    let width: Int
    let height: Int

    init(pixelFormat: MTLPixelFormat, width: Int, height: Int) {
        self.pixelFormat = pixelFormat
        self.width = width
        self.height = height
    }

    init(_ texture: MTLTexture) {
        self.init(pixelFormat: texture.pixelFormat, width: texture.width, height: texture.height)
    }
}
