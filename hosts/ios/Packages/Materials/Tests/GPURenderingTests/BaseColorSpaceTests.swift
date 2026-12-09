import CoreGraphics
import Foundation
import Metal
import Testing
@testable import GPURendering

@Suite("Base colour space")
struct BaseColorSpaceTests {
    /// A Base drawn in Display P3 and converted on the GPU reads back as the sRGB colours it was drawn with. Skipping
    /// the conversion would leave sRGB red as P3 bytes, about (234, 51, 35), far from (255, 0, 0).
    @Test func aBaseDrawnInDisplayP3ReadsBackAsTheSameSRGBColors() async throws {
        let context = try #require(GPUContext.shared)
        let sRGB = try #require(CGColorSpace(name: CGColorSpace.sRGB))
        let components: [[CGFloat]] = [[1, 0, 0, 1], [0.5, 0.5, 0.5, 1], [0.2, 0.6, 0.9, 1], [0, 1, 0, 0.5]]
        let fills = try components.map { try #require(CGColor(colorSpace: sRGB, components: $0)) }
        let paint: (CGContext) -> Void = { bitmap in
            for (index, fill) in fills.enumerated() {
                bitmap.setFillColor(fill)
                bitmap.fill(CGRect(x: index, y: 0, width: 1, height: 1))
            }
        }

        let base = try context.texture(width: fills.count, height: 1, draw: paint)
        let expected = try GPUContext.straightBGRA(width: fills.count, height: 1, colorSpace: sRGB, draw: paint)
        await Self.waitForGPU(on: context)

        let actual = Self.readBytes(of: base)
        #expect(zip(actual, expected).allSatisfy { abs(Int($0) - Int($1)) <= 2 })
    }
}

private extension BaseColorSpaceTests {
    /// Commands on one queue run in order, so an empty buffer committed after the conversion completes after it.
    static func waitForGPU(on context: GPUContextProtocol) async {
        guard let marker = context.queue(for: .materials).makeCommandBuffer() else { return }
        await withCheckedContinuation { continuation in
            marker.addCompletedHandler { _ in continuation.resume() }
            marker.commit()
        }
    }

    static func readBytes(of texture: MTLTexture) -> [UInt8] {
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
