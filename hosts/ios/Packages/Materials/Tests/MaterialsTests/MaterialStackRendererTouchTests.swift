import CoreGraphics
import Foundation
import Metal
import StructuredConcurrency
import StructuredConcurrencyTestSupport
import Testing
import TrUAPIHost
import UIKit
@testable import GPURendering
@testable import Materials

/// The renderer reads the enclosing Touch node each frame on the simulator's GPU, so a finger that moves or a trail
/// that grows shows in the next frame. A node that bleeds draws its children inside a clear margin.
@Suite("Material stack renderer touch and bleed on the GPU", .timeLimit(.minutes(2)))
@MainActor
struct MaterialStackRendererTouchTests {
    @Test func theTouchArgumentReachesTheShader() async throws {
        // Given
        let gpu = try #require(GPUContext.shared)
        let touch = StubNativeTouchArea()
        let renderer = try await preparedRenderer(layer: touchLayer(), on: gpu)
        renderer.touch = touch
        let target = try makeTarget(on: gpu)

        // When
        touch.touch = [1, 0, 0, 0]
        try await drawFrame(of: renderer, into: target, on: gpu)
        let first = redAndGreen(of: target)
        touch.touch = [0, 1, 0, 0]
        try await drawFrame(of: renderer, into: target, on: gpu)
        let second = redAndGreen(of: target)

        // Then
        #expect([first, second] == [RedAndGreen(red: 255, green: 0), RedAndGreen(red: 0, green: 255)])
    }

    @Test func aNewTrailRevisionRedrawsFromTheNewTrail() async throws {
        // Given
        let gpu = try #require(GPUContext.shared)
        let touch = StubNativeTouchArea()
        let renderer = try await preparedRenderer(layer: trailLayer(), on: gpu)
        renderer.touch = touch
        let target = try makeTarget(on: gpu)

        // When
        touch.trailImage = TrailImage(width: 1, height: 1, bytes: Data([255]), revision: 1)
        try await drawFrame(of: renderer, into: target, on: gpu)
        let marked = redAndGreen(of: target).red
        touch.trailImage = TrailImage(width: 1, height: 1, bytes: Data([0]), revision: 2)
        try await drawFrame(of: renderer, into: target, on: gpu)
        let cleared = redAndGreen(of: target).red

        // Then
        #expect([marked, cleared] == [255, 0])
    }

    /// Until a Touch node binds its trail, the trail reads as unmarked. Reading the noise there would show a scratch
    /// that never happened.
    @Test func theTrailReadsUnmarkedWhileNoTrailIsBound() async throws {
        // Given
        let gpu = try #require(GPUContext.shared)
        let renderer = try await preparedRenderer(layer: trailLayer(), on: gpu)
        let target = try makeTarget(on: gpu)

        // When
        try await drawFrame(of: renderer, into: target, on: gpu)

        // Then
        #expect(redAndGreen(of: target).red == 0)
    }

    /// A new Touch area starts its trail again, so a trail of the old area with the same revision must not be reused.
    @Test func aNewTouchAreaDrawsItsOwnTrailAtTheSameRevision() async throws {
        // Given
        let gpu = try #require(GPUContext.shared)
        let renderer = try await preparedRenderer(layer: trailLayer(), on: gpu)
        let target = try makeTarget(on: gpu)
        let old = StubNativeTouchArea()
        old.trailImage = TrailImage(width: 1, height: 1, bytes: Data([255]), revision: 1)
        let new = StubNativeTouchArea()
        new.trailImage = TrailImage(width: 1, height: 1, bytes: Data([0]), revision: 1)

        // When
        renderer.touch = old
        try await drawFrame(of: renderer, into: target, on: gpu)
        let marked = redAndGreen(of: target).red
        renderer.touch = new
        try await drawFrame(of: renderer, into: target, on: gpu)
        let cleared = redAndGreen(of: target).red

        // Then
        #expect([marked, cleared] == [255, 0])
    }

    /// `Elapsed` counts from the first frame, and from the first frame again once a new tree keeps the renderer, so
    /// an entry animation plays for each tree.
    @Test func elapsedCountsFromTheFirstFrameAndRestartsForANewTree() async throws {
        // Given
        let gpu = try #require(GPUContext.shared)
        let renderer = try await preparedRenderer(layer: touchLayer(), on: gpu)

        // When
        let readings = [renderer.elapsed(at: 10), renderer.elapsed(at: 12)]
        renderer.restartElapsed()
        let restarted = [renderer.elapsed(at: 20), renderer.elapsed(at: 21)]

        // Then
        #expect(readings + restarted == [0, 2, 0, 1])
    }

    /// The surface redraws only when the draw revision moves. A new touch area starts its own revision at zero, so a
    /// key summed from the Base and the area could repeat an earlier value and skip a frame.
    @Test func theDrawRevisionMovesOnEveryBaseAndTouchChangeWithoutRepeating() async throws {
        // Given
        let gpu = try #require(GPUContext.shared)
        let renderer = try await preparedRenderer(layer: touchLayer(), on: gpu)
        var revisions = [renderer.drawRevision]

        // When
        renderer.touch = StubNativeTouchArea()
        renderer.markTouchChanged()
        revisions.append(renderer.drawRevision)
        try renderer.setBase(width: 2, height: 2) { _ in }
        revisions.append(renderer.drawRevision)
        renderer.touch = StubNativeTouchArea()
        renderer.markTouchChanged()
        revisions.append(renderer.drawRevision)
        renderer.markTouchChanged()
        revisions.append(renderer.drawRevision)

        // Then
        #expect(revisions == [1, 2, 3, 4, 5])
    }

    /// Turning Reduce Motion on while a card is on screen shows its entry animation's end from the next frame, with
    /// no new touch binding to pick the setting up.
    @Test func reduceMotionIsReadEveryFrame() async throws {
        // Given
        let gpu = try #require(GPUContext.shared)
        let renderer = try await preparedRenderer(layer: touchLayer(), on: gpu)
        let touch = StubNativeTouchArea()
        touch.replay = 2
        renderer.touch = touch
        let target = try makeTarget(on: gpu)
        let movingFrame = GPUFrame(time: 0, motion: nil, timeFrozen: false)
        let frozenFrame = GPUFrame(time: 0, motion: nil, timeFrozen: true)

        // When
        let before = ElapsedAndReplay(renderer.frameInputs(frame: movingFrame, target: target))
        let reduced = ElapsedAndReplay(renderer.frameInputs(frame: frozenFrame, target: target))
        renderer.restartElapsed()
        let after = ElapsedAndReplay(renderer.frameInputs(frame: movingFrame, target: target))

        // Then
        #expect([before, reduced, after] == [
            ElapsedAndReplay(elapsed: 0, replay: 2),
            ElapsedAndReplay(elapsed: 3_600, replay: 3_600),
            ElapsedAndReplay(elapsed: 0, replay: 2)
        ])
    }

    /// The layers of a node that bleeds draw past it, so the Base leaves the margin clear and the children inside it.
    /// Children drawn over the margin would smear past the node.
    @Test func aBleedingBaseKeepsTheChildrenInsideAClearMargin() async throws {
        // Given
        let gpu = try #require(GPUContext.shared)
        let renderer = try await preparedRenderer(layer: baseLayer(), on: gpu)
        let target = try makeTarget(on: gpu, side: 4)

        // When
        try renderer.setBase(size: CGSize(width: 2, height: 2), bleed: 1, scale: 1) { nodeBounds in
            UIColor.red.setFill()
            UIRectFill(nodeBounds)
            return true
        }
        try await drawFrame(of: renderer, into: target, on: gpu)

        // Then
        let margin = pixel(of: target, x: 0, y: 0)
        let child = pixel(of: target, x: 1, y: 1)
        #expect(margin == BGRA(blue: 0, green: 0, red: 0, alpha: 0))
        #expect(child.alpha == 255 && child.red > 200 && child.blue < 50)
    }

    @Test func onlyANodeThatBleedsMovesItsSurface() {
        #expect([
            MaterialsSurfacePlacement(bleed: 0, canLift: true),
            MaterialsSurfacePlacement(bleed: 0, canLift: false),
            MaterialsSurfacePlacement(bleed: 8, canLift: true),
            MaterialsSurfacePlacement(bleed: 8, canLift: false)
        ] == [.overNode, .overNode, .lifted, .grown(by: 8)])
    }
}

private struct BGRA: Equatable {
    let blue: UInt8
    let green: UInt8
    let red: UInt8
    let alpha: UInt8
}

private func pixel(of texture: MTLTexture, x column: Int, y row: Int) -> BGRA {
    var bytes = [UInt8](repeating: 0, count: 4)
    texture.getBytes(&bytes, bytesPerRow: 4, from: MTLRegionMake2D(column, row, 1, 1), mipmapLevel: 0)
    return BGRA(blue: bytes[0], green: bytes[1], red: bytes[2], alpha: bytes[3])
}

private struct ElapsedAndReplay: Equatable {
    let elapsed: Float
    let replay: Float
}

private extension ElapsedAndReplay {
    init(_ inputs: MaterialFrameInputs) {
        self.init(elapsed: inputs.elapsed, replay: inputs.replay)
    }
}

private struct RedAndGreen: Equatable {
    let red: UInt8
    let green: UInt8
}

private let touchFragment = """
#include <metal_stdlib>
struct Uniforms { metal::float4 touch; };
struct FragmentInput { metal::float2 uv [[user(loc0), center_perspective]]; };
struct FragmentOutput { metal::float4 result [[color(0)]]; };
fragment FragmentOutput material_fragment(
  FragmentInput varyings [[stage_in]]
, constant Uniforms& global [[buffer(0)]]
) {
    return FragmentOutput { metal::float4(global.touch.x, global.touch.y, 0.0, 1.0) };
}
"""

private let trailFragment = """
#include <metal_stdlib>
struct FragmentInput { metal::float2 uv [[user(loc0), center_perspective]]; };
struct FragmentOutput { metal::float4 result [[color(0)]]; };
fragment FragmentOutput material_fragment(
  FragmentInput varyings [[stage_in]]
, metal::texture2d<float, metal::access::sample> r_trail [[texture(0)]]
, metal::sampler trail_sampler [[sampler(0)]]
) {
    float marked = r_trail.sample(trail_sampler, varyings.uv).r;
    return FragmentOutput { metal::float4(marked, 0.0, 0.0, 1.0) };
}
"""

private let baseFragment = """
#include <metal_stdlib>
struct FragmentInput { metal::float2 uv [[user(loc0), center_perspective]]; };
struct FragmentOutput { metal::float4 result [[color(0)]]; };
fragment FragmentOutput material_fragment(
  FragmentInput varyings [[stage_in]]
, metal::texture2d<float, metal::access::sample> r_base [[texture(0)]]
, metal::sampler base_sampler [[sampler(0)]]
) {
    return FragmentOutput { r_base.sample(base_sampler, varyings.uv) };
}
"""

private func baseLayer() throws -> ReadyLayer {
    try layer(fragment: baseFragment, uniforms: [], textures: [Texture(name: "r_base", role: .base)], args: [])
}

private func touchLayer() throws -> ReadyLayer {
    try layer(
        fragment: touchFragment,
        uniforms: [Uniform(name: "touch", kind: .vec4, stage: .fragment, offset: 0, role: .argument(0))],
        textures: [],
        args: [.touch]
    )
}

private func trailLayer() throws -> ReadyLayer {
    try layer(
        fragment: trailFragment,
        uniforms: [],
        textures: [Texture(name: "r_trail", role: .argument(0))],
        args: [.samplerFloat(.trail)]
    )
}

private func layer(
    fragment: String,
    uniforms: [Uniform],
    textures: [Texture],
    args: [Parameter]
) throws -> ReadyLayer {
    try ReadyLayer(
        material: Data(repeating: 0, count: 32),
        shader: MaterialShader(
            vertex: OrientationLayerFixture.source("orientation.vertex"),
            fragment: fragment,
            uniforms: [
                Uniform(name: "_shaderlab_target_flip", kind: .float, stage: .vertex, offset: 0, role: .targetFlip)
            ] + uniforms,
            vertexBlockSize: 16,
            fragmentBlockSize: 16,
            textures: textures,
            readsTime: false,
            readsMotion: false
        ),
        args: args
    )
}

@MainActor
private func preparedRenderer(layer: ReadyLayer, on gpu: GPUContext) async throws -> MaterialStackRenderer {
    let renderer = MaterialStackRenderer(
        layers: [layer],
        noiseSeed: 0,
        images: [:],
        noiseCache: MaterialNoiseCache(
            generate: { _ in Data([255]) },
            upload: { bytes in try gpu.texture(r8: bytes, width: 1, height: 1) }
        )
    )
    try await renderer.prepare(context: gpu)
    try renderer.setBase(width: 2, height: 2) { _ in }
    return renderer
}

private func makeTarget(on gpu: GPUContext, side: Int = 2) throws -> MTLTexture {
    let descriptor = MTLTextureDescriptor.texture2DDescriptor(
        pixelFormat: .bgra8Unorm,
        width: side,
        height: side,
        mipmapped: false
    )
    descriptor.usage = [.renderTarget, .shaderRead]
    return try #require(gpu.device.makeTexture(descriptor: descriptor))
}

private func drawFrame(of renderer: MaterialStackRenderer, into target: MTLTexture, on gpu: GPUContext) async throws {
    let commandBuffer = try #require(gpu.queue(for: .materials).makeCommandBuffer())
    renderer.encode(frame: GPUFrame(time: 0, motion: nil, timeFrozen: false), into: commandBuffer, target: target)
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

/// The first pixel of a BGRA texture.
private func redAndGreen(of texture: MTLTexture) -> RedAndGreen {
    var pixel = [UInt8](repeating: 0, count: 4)
    texture.getBytes(&pixel, bytesPerRow: 4, from: MTLRegionMake2D(0, 0, 1, 1), mipmapLevel: 0)
    return RedAndGreen(red: pixel[2], green: pixel[1])
}
