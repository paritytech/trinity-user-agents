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

/// The renderer drives the core's own orientation Material on the simulator's GPU. The Base decides each row, so the
/// colours at the top and bottom of the target show which way the Base was drawn.
@Suite("Material stack renderer on the GPU", .timeLimit(.minutes(2)))
struct MaterialStackRendererTests {
    @Test func aBrokenFragmentFailsToPrepare() async throws {
        let fragment = try OrientationLayerFixture.source("orientation.fragment")
            .replacingOccurrences(of: "metal::float4", with: "float5")
        let renderer = try makeRenderer(fragment: fragment)
        let gpu = try #require(GPUContext.shared)

        await #expect(throws: MaterialLayerFailure.self) {
            try await renderer.prepare(context: gpu)
        }
    }

    @Test func aStackWithBrokenLayersFailsAtTheLowestOne() async throws {
        let fragment = try OrientationLayerFixture.source("orientation.fragment")
            .replacingOccurrences(of: "metal::float4", with: "float5")
        let renderer = try makeRenderer(fragment: fragment, layerCount: 2)
        let gpu = try #require(GPUContext.shared)

        let failure = try await #require(throws: MaterialLayerFailure.self) {
            try await renderer.prepare(context: gpu)
        }

        #expect(failure.layer == 0)
    }

    @Test func theTopRowOfTheBaseDrawsAtTheTop() async throws {
        let gpu = try #require(GPUContext.shared)
        let renderer = try makeRenderer(fragment: OrientationLayerFixture.source("orientation.fragment"))
        try await renderer.prepare(context: gpu)
        try setBase(twoRowBase(), on: renderer)
        let target = try makeTarget(on: gpu)
        let commandBuffer = try #require(gpu.queue(for: .materials).makeCommandBuffer())

        renderer.encode(frame: GPUFrame(time: 0, motion: nil), into: commandBuffer, target: target)
        try await completed(commandBuffer)

        let top = blueAndRed(of: target, row: 0)
        let bottom = blueAndRed(of: target, row: 1)
        #expect(top.red > top.blue)
        #expect(bottom.blue > bottom.red)
    }

    @Test func aTwoLayerStackStillDrawsTheBaseTopRowAtTheTop() async throws {
        let gpu = try #require(GPUContext.shared)
        let fragment = try OrientationLayerFixture.source("orientation.fragment")
        let renderer = try makeRenderer(fragment: fragment, layerCount: 2)
        try await renderer.prepare(context: gpu)
        try setBase(twoRowBase(), on: renderer)
        let target = try makeTarget(on: gpu)
        let commandBuffer = try #require(gpu.queue(for: .materials).makeCommandBuffer())

        renderer.encode(frame: GPUFrame(time: 0, motion: nil), into: commandBuffer, target: target)
        try await completed(commandBuffer)

        let top = blueAndRed(of: target, row: 0)
        let bottom = blueAndRed(of: target, row: 1)
        #expect(top.red > top.blue)
        #expect(bottom.blue > bottom.red)
    }

    @Test func aStaticFirstLayerKeepsTheBaseTopRowAtTheTopOnLaterFrames() async throws {
        let gpu = try #require(GPUContext.shared)
        let fragment = try OrientationLayerFixture.source("orientation.fragment")
        let renderer = try makeRenderer(fragment: fragment, layerCount: 2, lastLayerReadsTime: true)
        try await renderer.prepare(context: gpu)
        try setBase(twoRowBase(), on: renderer)
        let target = try makeTarget(on: gpu)

        try await drawFrame(of: renderer, into: target, on: gpu, time: 0)
        expectRedAboveBlue(target)
        try await drawFrame(of: renderer, into: target, on: gpu, time: 1)
        expectRedAboveBlue(target)
    }

    @Test func aNewBaseRedrawsTheStaticLayers() async throws {
        let gpu = try #require(GPUContext.shared)
        let fragment = try OrientationLayerFixture.source("orientation.fragment")
        let renderer = try makeRenderer(fragment: fragment, layerCount: 2, lastLayerReadsTime: true)
        try await renderer.prepare(context: gpu)
        try setBase(twoRowBase(), on: renderer)
        let target = try makeTarget(on: gpu)
        try await drawFrame(of: renderer, into: target, on: gpu, time: 0)

        try setBase(twoRowBase(blueOnTop: true), on: renderer)
        try await drawFrame(of: renderer, into: target, on: gpu, time: 1)

        let top = blueAndRed(of: target, row: 0)
        #expect(top.blue > top.red)
    }

    @MainActor
    @Test(arguments: [1, 2] as [CGFloat])
    func aUIKitDrawFillsTheBaseUprightAtEveryScale(scale: CGFloat) async throws {
        let gpu = try #require(GPUContext.shared)
        let renderer = try makeRenderer(fragment: OrientationLayerFixture.source("orientation.fragment"))
        try await renderer.prepare(context: gpu)
        try renderer.setBase(size: CGSize(width: 2, height: 2), scale: scale) { rect in
            let (top, bottom) = rect.divided(atDistance: rect.height / 2, from: .minYEdge)
            UIColor.red.setFill()
            UIRectFill(top)
            UIColor.blue.setFill()
            UIRectFill(bottom)
            return true
        }
        let target = try makeTarget(on: gpu)

        try await drawFrame(of: renderer, into: target, on: gpu, time: 0)
        expectRedAboveBlue(target)
    }

    @MainActor
    @Test func aDrawThatFailsLeavesNoBase() async throws {
        let gpu = try #require(GPUContext.shared)
        let renderer = try makeRenderer(fragment: OrientationLayerFixture.source("orientation.fragment"))
        try await renderer.prepare(context: gpu)

        #expect {
            try renderer.setBase(size: CGSize(width: 2, height: 2), scale: 1) { _ in false }
        } throws: { error in
            if case .snapshotUnavailable? = error as? MaterialStackRendererError { return true }
            return false
        }
        #expect(renderer.hasBase == false)
    }

    @MainActor
    @Test func aSnapshotOfAViewOutsideAWindowThrowsSnapshotUnavailable() async throws {
        let gpu = try #require(GPUContext.shared)
        let renderer = try makeRenderer(fragment: OrientationLayerFixture.source("orientation.fragment"))
        try await renderer.prepare(context: gpu)

        #expect {
            try renderer.setBase(snapshotOf: splitView(), size: CGSize(width: 2, height: 2), scale: 1)
        } throws: { error in
            if case .snapshotUnavailable? = error as? MaterialStackRendererError { return true }
            return false
        }
        #expect(renderer.hasBase == false)
    }

    @Test func aBaseSurvivesWhileAnotherSurfaceShowsTheRenderer() async throws {
        let gpu = try #require(GPUContext.shared)
        let renderer = try makeRenderer(fragment: OrientationLayerFixture.source("orientation.fragment"))
        try await renderer.prepare(context: gpu)
        renderer.surfaceDidChange(isInWindow: true)
        renderer.surfaceDidChange(isInWindow: true)
        try setBase(twoRowBase(), on: renderer)

        renderer.surfaceDidChange(isInWindow: false)
        #expect(renderer.hasBase == true)

        renderer.surfaceDidChange(isInWindow: false)
        #expect(renderer.hasBase == false)
    }

    @Test func aRendererLeftOutOfItsWindowDrawsNothingOverItsNode() async throws {
        let gpu = try #require(GPUContext.shared)
        let renderer = try makeRenderer(fragment: OrientationLayerFixture.source("orientation.fragment"))
        try await renderer.prepare(context: gpu)
        renderer.surfaceDidChange(isInWindow: true)
        try setBase(twoRowBase(), on: renderer)
        let target = try makeTarget(on: gpu)
        try await drawFrame(of: renderer, into: target, on: gpu, time: 0)

        renderer.surfaceDidChange(isInWindow: false)
        try await drawFrame(of: renderer, into: target, on: gpu, time: 0)

        #expect(renderer.hasBase == false)
        #expect(pixels(of: target) == [UInt8](repeating: 0, count: 16))

        renderer.surfaceDidChange(isInWindow: false)
        renderer.surfaceDidChange(isInWindow: true)
        #expect(renderer.isInWindow == true)
    }

    @Test func returningToAWindowAsksForANewBaseThatDrawsTheSamePixels() async throws {
        let gpu = try #require(GPUContext.shared)
        let fragment = try OrientationLayerFixture.source("orientation.fragment")
        let renderer = try makeRenderer(fragment: fragment, layerCount: 2, lastLayerReadsTime: true)
        try await renderer.prepare(context: gpu)
        renderer.surfaceDidChange(isInWindow: true)
        let base = try twoRowBase()
        try setBase(base, on: renderer)
        let target = try makeTarget(on: gpu)
        try await drawFrame(of: renderer, into: target, on: gpu, time: 0)
        let framePixels = pixels(of: target)

        renderer.surfaceDidChange(isInWindow: false)
        renderer.surfaceDidChange(isInWindow: true)
        #expect(renderer.baseRequests == 1)

        try setBase(base, on: renderer)
        try await drawFrame(of: renderer, into: target, on: gpu, time: 0)
        #expect(pixels(of: target) == framePixels)
    }

    @Test func enteringAWindowBeforeAnyBaseDoesNotAskForOne() throws {
        let renderer = try makeRenderer(fragment: OrientationLayerFixture.source("orientation.fragment"))

        renderer.surfaceDidChange(isInWindow: true)

        #expect(renderer.baseRequests == 0)
    }

    @Test func aBaseThatHasNotDrawnReportsNoDrawnBase() async throws {
        let gpu = try #require(GPUContext.shared)
        let renderer = try makeRenderer(fragment: OrientationLayerFixture.source("orientation.fragment"))
        try await renderer.prepare(context: gpu)

        try setBase(twoRowBase(), on: renderer)

        #expect(renderer.hasBase == true)
        #expect(renderer.hasDrawnBase == false)
    }

    @MainActor
    @Test func aFrameDrawnFromTheBaseMarksItDrawnAndTheLastSurfaceLeavingClearsIt() async throws {
        let gpu = try #require(GPUContext.shared)
        let renderer = try makeRenderer(fragment: OrientationLayerFixture.source("orientation.fragment"))
        try await renderer.prepare(context: gpu)
        renderer.surfaceDidChange(isInWindow: true)
        try setBase(twoRowBase(), on: renderer)
        let target = try makeTarget(on: gpu)
        let commandBuffer = try #require(gpu.queue(for: .materials).makeCommandBuffer())

        renderer.encode(frame: GPUFrame(time: 0, motion: nil), into: commandBuffer, target: target)
        #expect(renderer.hasDrawnBase == false)
        try await completed(commandBuffer)
        try await awaitDrawnBase(renderer)
        #expect(renderer.hasDrawnBase == true)

        renderer.surfaceDidChange(isInWindow: false)
        #expect(renderer.hasDrawnBase == false)
    }
}

private extension MaterialStackRendererTests {
    func makeRenderer(
        fragment: String,
        layerCount: Int = 1,
        lastLayerReadsTime: Bool = false
    ) throws -> MaterialStackRenderer {
        let gpu = try #require(GPUContext.shared)
        let noiseCache = MaterialNoiseCache(
            generate: { _ in Data([0]) },
            upload: { bytes in try gpu.texture(r8: bytes, width: 1, height: 1) }
        )
        return try MaterialStackRenderer(
            layers: (0 ..< layerCount).map { index in
                var layer = try OrientationLayerFixture.layer(material: 0, fragment: fragment)
                layer.shader.readsTime = lastLayerReadsTime && index == layerCount - 1
                return layer
            },
            noiseSeed: 0,
            images: [:],
            noiseCache: noiseCache
        )
    }

    func setBase(_ image: CGImage, on renderer: MaterialStackRenderer) throws {
        try renderer.setBase(width: image.width, height: image.height) { bitmap in
            bitmap.draw(image, in: CGRect(x: 0, y: 0, width: image.width, height: image.height))
        }
    }

    /// A 2x2 Base whose top row is red and bottom row is blue, or the reverse when `blueOnTop`. Core Graphics counts
    /// rows from the bottom, so y 1 is the top row.
    func twoRowBase(blueOnTop: Bool = false) throws -> CGImage {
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
        let blue = CGColor(red: 0, green: 0, blue: 1, alpha: 1)
        let red = CGColor(red: 1, green: 0, blue: 0, alpha: 1)
        context.setFillColor(blueOnTop ? red : blue)
        context.fill(CGRect(x: 0, y: 0, width: 2, height: 1))
        context.setFillColor(blueOnTop ? blue : red)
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

    /// Encodes one frame into its own command buffer and waits for the GPU to finish it.
    func drawFrame(
        of renderer: MaterialStackRenderer,
        into target: MTLTexture,
        on gpu: GPUContext,
        time: TimeInterval
    ) async throws {
        let commandBuffer = try #require(gpu.queue(for: .materials).makeCommandBuffer())
        renderer.encode(frame: GPUFrame(time: time, motion: nil), into: commandBuffer, target: target)
        try await completed(commandBuffer)
    }

    /// A 2x2 point view whose top row is red and bottom row is blue.
    @MainActor
    func splitView() -> UIView {
        let view = UIView(frame: CGRect(x: 0, y: 0, width: 2, height: 2))
        let top = UIView(frame: CGRect(x: 0, y: 0, width: 2, height: 1))
        top.backgroundColor = .red
        let bottom = UIView(frame: CGRect(x: 0, y: 1, width: 2, height: 1))
        bottom.backgroundColor = .blue
        view.addSubview(top)
        view.addSubview(bottom)
        return view
    }

    /// For a target drawn from a Base whose top row is red and bottom row is blue.
    func expectRedAboveBlue(_ target: MTLTexture) {
        let top = blueAndRed(of: target, row: 0)
        let bottom = blueAndRed(of: target, row: 1)
        #expect(top.red > top.blue)
        #expect(bottom.blue > bottom.red)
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

    /// Returns once `renderer` has drawn its Base, failing rather than hanging if it never does. Observation is armed
    /// before each check, so a change between two checks wakes the wait rather than being missed.
    @MainActor
    func awaitDrawnBase(_ renderer: MaterialStackRenderer) async throws {
        try await withTimeout(.hangGuard) { @MainActor in
            let (changes, signal) = AsyncStream.makeStream(of: Void.self)
            while true {
                try Task.checkCancellation()
                if withObservationTracking({ renderer.hasDrawnBase }, onChange: { signal.yield() }) { return }
                for await _ in changes {
                    break
                }
            }
        }
    }

    /// The first pixel of `row`, read from a BGRA texture.
    func blueAndRed(of texture: MTLTexture, row: Int) -> (blue: UInt8, red: UInt8) {
        var pixel = [UInt8](repeating: 0, count: 4)
        texture.getBytes(&pixel, bytesPerRow: 4, from: MTLRegionMake2D(0, row, 1, 1), mipmapLevel: 0)
        return (pixel[0], pixel[2])
    }

    /// Every byte of a BGRA texture, row by row.
    func pixels(of texture: MTLTexture) -> [UInt8] {
        var bytes = [UInt8](repeating: 0, count: texture.width * texture.height * 4)
        texture.getBytes(
            &bytes,
            bytesPerRow: texture.width * 4,
            from: MTLRegionMake2D(0, 0, texture.width, texture.height),
            mipmapLevel: 0
        )
        return bytes
    }
}
