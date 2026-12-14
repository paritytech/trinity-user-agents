import CoreGraphics
import Foundation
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
        let expected: [UInt8] = [
            0, 0, 255, 255,
            128, 128, 128, 255,
            230, 153, 51, 255,
            0, 255, 0, 128
        ]
        await waitForGPU(on: context)

        let actual = readBytes(of: base)
        #expect(zip(actual, expected).allSatisfy { abs(Int($0) - Int($1)) <= 2 })
    }
}
