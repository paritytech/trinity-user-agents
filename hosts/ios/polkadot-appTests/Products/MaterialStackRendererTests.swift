import CoreGraphics
import Foundation
import Metal
import StructuredConcurrency
import StructuredConcurrencyTestSupport
import Testing
import TrUAPIHost
@testable import GPURendering
@testable import polkadot_app

/// The renderer drives the core's own orientation Material on the simulator's GPU. The Base decides each row, so the
/// colours at the top and bottom of the target show which way the Base was drawn.
@Suite("Material stack renderer on the GPU", .timeLimit(.minutes(1)))
struct MaterialStackRendererTests {
    @Test func theCoreWrittenShaderBuildsAPipeline() async throws {
        let renderer = try makeRenderer(fragment: OrientationLayerFixture.source("orientation.fragment"))

        try await renderer.prepare(context: #require(GPUContext.shared))
    }

    @Test func aBrokenFragmentFailsToPrepare() async throws {
        let fragment = try OrientationLayerFixture.source("orientation.fragment")
            .replacingOccurrences(of: "metal::float4", with: "float5")
        let renderer = try makeRenderer(fragment: fragment)
        let gpu = try #require(GPUContext.shared)

        await #expect(throws: MaterialLayerFailure.self) {
            try await renderer.prepare(context: gpu)
        }
    }

    @Test func theTopRowOfTheBaseDrawsAtTheTop() async throws {
        let gpu = try #require(GPUContext.shared)
        let renderer = try makeRenderer(fragment: OrientationLayerFixture.source("orientation.fragment"))
        try await renderer.prepare(context: gpu)
        try renderer.setBase(twoRowBase())
        let target = try makeTarget(on: gpu)
        let commandBuffer = try #require(gpu.queue(for: .materials).makeCommandBuffer())

        renderer.encode(frame: GPUFrame(time: 0, motion: nil), into: commandBuffer, target: target)
        try await completed(commandBuffer)

        let top = blueAndRed(of: target, row: 0)
        let bottom = blueAndRed(of: target, row: 1)
        #expect(top.red > top.blue)
        #expect(bottom.blue > bottom.red)
    }

    @Test func eachPixelFormatCompilesOnce() async throws {
        let gpu = try #require(GPUContext.shared)
        let intermediate = try pipelineDescription(pixelFormat: .rgba32Float, blending: .none)
        let surface = try pipelineDescription(pixelFormat: .bgra8Unorm, blending: .sourceOver)

        let intermediatePipeline = try await gpu.pipeline(intermediate)
        let intermediateAgain = try await gpu.pipeline(intermediate)
        let surfacePipeline = try await gpu.pipeline(surface)

        #expect(intermediateAgain === intermediatePipeline)
        #expect(surfacePipeline !== intermediatePipeline)
    }
}

private extension MaterialStackRendererTests {
    func makeRenderer(fragment: String) throws -> MaterialStackRenderer {
        try MaterialStackRenderer(
            layers: [OrientationLayerFixture.layer(material: 0, fragment: fragment)],
            noiseSeed: 0,
            images: [:],
            noiseCache: #require(MaterialNoiseCache.shared)
        )
    }

    func pipelineDescription(pixelFormat: MTLPixelFormat, blending: GPUBlending) throws -> GPUPipelineDescription {
        try GPUPipelineDescription(
            vertexSource: OrientationLayerFixture.source("orientation.vertex"),
            vertexFunction: "material_vertex",
            fragmentSource: OrientationLayerFixture.source("orientation.fragment"),
            fragmentFunction: "material_fragment",
            pixelFormat: pixelFormat,
            vertexLayout: .float2Position,
            blending: blending
        )
    }

    /// A 2x2 Base whose top row is red and bottom row is blue. Core Graphics counts rows from the bottom, so y 1 is
    /// the top row.
    func twoRowBase() throws -> CGImage {
        let colourSpace = CGColorSpaceCreateDeviceRGB()
        let context = try #require(CGContext(
            data: nil,
            width: 2,
            height: 2,
            bitsPerComponent: 8,
            bytesPerRow: 0,
            space: colourSpace,
            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
        ))
        context.setFillColor(red: 0, green: 0, blue: 1, alpha: 1)
        context.fill(CGRect(x: 0, y: 0, width: 2, height: 1))
        context.setFillColor(red: 1, green: 0, blue: 0, alpha: 1)
        context.fill(CGRect(x: 0, y: 1, width: 2, height: 1))
        return try #require(context.makeImage())
    }

    func makeTarget(on gpu: GPUContext) throws -> MTLTexture {
        let descriptor = MTLTextureDescriptor.texture2DDescriptor(
            pixelFormat: .bgra8Unorm,
            width: 2,
            height: 2,
            mipmapped: false
        )
        descriptor.usage = [.renderTarget, .shaderRead]
        return try #require(gpu.device.makeTexture(descriptor: descriptor))
    }

    /// Commits `commandBuffer`, then returns once the GPU completes it. Fails instead of hanging if it never does.
    func completed(_ commandBuffer: MTLCommandBuffer) async throws {
        let (completions, signal) = AsyncStream.makeStream(of: Void.self)
        commandBuffer.addCompletedHandler { _ in signal.yield() }
        commandBuffer.commit()
        try await withTimeout(.hangGuard) {
            for await _ in completions {
                return
            }
            throw CancellationError()
        }
    }

    /// The first pixel of `row`, read from a BGRA texture.
    func blueAndRed(of texture: MTLTexture, row: Int) -> (blue: UInt8, red: UInt8) {
        var pixel = [UInt8](repeating: 0, count: 4)
        texture.getBytes(&pixel, bytesPerRow: 4, from: MTLRegionMake2D(0, row, 1, 1), mipmapLevel: 0)
        return (pixel[0], pixel[2])
    }
}
