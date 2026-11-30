import Foundation
import Metal
import SwiftUI
import Testing
@testable import GPURendering

/// Runs on the real GPU. A Material drawn on several cards must compile once, and the base and noise
/// textures must hold exactly what the renderer was given.
@Suite("GPU context")
struct GPUContextTests {
    @Test func sameSourcesReturnTheCachedPipeline() async throws {
        let context = try GPUContext()

        let first = try await context.pipeline(Self.description)
        let second = try await context.pipeline(Self.description)

        #expect(first === second)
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
}

private extension GPUContextTests {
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

    static let description = GPUPipelineDescription(
        vertexSource: source,
        vertexFunction: "material_vertex",
        fragmentSource: source,
        fragmentFunction: "material_fragment",
        pixelFormat: .bgra8Unorm,
        vertexLayout: .float2Position
    )
}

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
