import CoreGraphics
import Foundation
import Metal
import Testing
import TrUAPIHost
@testable import GPURendering
@testable import polkadot_app

/// The renderer drives the core's own orientation Material on the simulator's GPU. The Base decides each row, so the
/// colours at the top and bottom of the target show which way the Base was drawn.
@Suite("Material stack renderer on the GPU")
struct MaterialStackRendererTests {
    @Test func theCoreWrittenShaderBuildsAPipeline() async throws {
        let renderer = try makeRenderer(fragment: shaderSource("orientation.fragment"))

        try await renderer.prepare(context: #require(GPUContext.shared))
    }

    @Test func aBrokenFragmentFailsToPrepare() async throws {
        let fragment = try shaderSource("orientation.fragment")
            .replacingOccurrences(of: "metal::float4", with: "float5")
        let renderer = try makeRenderer(fragment: fragment)
        let gpu = try #require(GPUContext.shared)

        await #expect(throws: MaterialLayerFailure.self) {
            try await renderer.prepare(context: gpu)
        }
    }

    @Test func theTopRowOfTheBaseDrawsAtTheTop() async throws {
        let gpu = try #require(GPUContext.shared)
        let renderer = try makeRenderer(fragment: shaderSource("orientation.fragment"))
        try await renderer.prepare(context: gpu)
        try renderer.setBase(twoRowBase())
        let target = try makeTarget(on: gpu)
        let commandBuffer = try #require(gpu.queue(for: .materials).makeCommandBuffer())

        renderer.encode(frame: GPUFrame(time: 0, motion: nil), into: commandBuffer, target: target)
        await completed(commandBuffer)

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

private final class MaterialStackFixtures {}

private extension MaterialStackRendererTests {
    func makeRenderer(fragment: String) throws -> MaterialStackRenderer {
        let layer = try orientationLayer(vertex: shaderSource("orientation.vertex"), fragment: fragment)
        return try MaterialStackRenderer(
            layers: [layer],
            noiseSeed: 0,
            images: [:],
            noiseCache: #require(MaterialNoiseCache.shared)
        )
    }

    func shaderSource(_ name: String) throws -> String {
        let url = try #require(
            Bundle(for: MaterialStackFixtures.self).url(forResource: name, withExtension: "msl"),
            "missing fixture \(name).msl"
        )
        return try String(contentsOf: url, encoding: .utf8)
    }

    func pipelineDescription(pixelFormat: MTLPixelFormat, blending: GPUBlending) throws -> GPUPipelineDescription {
        try GPUPipelineDescription(
            vertexSource: shaderSource("orientation.vertex"),
            vertexFunction: "material_vertex",
            fragmentSource: shaderSource("orientation.fragment"),
            fragmentFunction: "material_fragment",
            pixelFormat: pixelFormat,
            vertexLayout: .float2Position,
            blending: blending
        )
    }

    /// The uniforms and texture slots the core wrote for the orientation Material.
    func orientationLayer(vertex: String, fragment: String) -> ReadyLayer {
        ReadyLayer(
            material: Data(repeating: 0, count: 32),
            shader: MaterialShader(
                vertex: vertex,
                fragment: fragment,
                uniforms: [
                    Uniform(name: "_shaderlab_target_flip", kind: .float, stage: .vertex, offset: 0, role: .targetFlip),
                    Uniform(name: "sl_time", kind: .float, stage: .fragment, offset: 0, role: .time),
                    Uniform(name: "sl_tilt", kind: .vec2, stage: .fragment, offset: 8, role: .tilt),
                    Uniform(name: "sl_resolution", kind: .vec2, stage: .fragment, offset: 16, role: .resolution),
                    Uniform(name: "sl_orientation", kind: .vec3, stage: .fragment, offset: 32, role: .orientation),
                    Uniform(name: "sl_rotation", kind: .mat3, stage: .fragment, offset: 48, role: .rotation),
                    Uniform(
                        name: "_shaderlab_sampling_r_input",
                        kind: .int,
                        stage: .fragment,
                        offset: 96,
                        role: .samplingMode(1)
                    )
                ],
                vertexBlockSize: 16,
                fragmentBlockSize: 112,
                textures: [
                    Texture(name: "r_base", role: .base),
                    Texture(name: "r_input", role: .input),
                    Texture(name: "r_noise", role: .noise)
                ],
                readsTime: false,
                readsMotion: false
            ),
            args: []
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

    func completed(_ commandBuffer: MTLCommandBuffer) async {
        await withCheckedContinuation { continuation in
            commandBuffer.addCompletedHandler { _ in continuation.resume() }
            commandBuffer.commit()
        }
    }

    /// The first pixel of `row`, read from a BGRA texture.
    func blueAndRed(of texture: MTLTexture, row: Int) -> (blue: UInt8, red: UInt8) {
        var pixel = [UInt8](repeating: 0, count: 4)
        texture.getBytes(&pixel, bytesPerRow: 4, from: MTLRegionMake2D(0, row, 1, 1), mipmapLevel: 0)
        return (pixel[0], pixel[2])
    }
}
