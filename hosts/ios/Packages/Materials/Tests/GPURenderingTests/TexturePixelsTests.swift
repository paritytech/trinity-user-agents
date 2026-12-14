import CoreGraphics
import Foundation
import Testing
@testable import GPURendering

@Suite("Texture pixels")
struct TexturePixelsTests {
    /// A Material samples the Base with row 0 at the top. A flipped bitmap would draw the Base upside down.
    @Test func baseKeepsTheTopRowFirst() async throws {
        let context = try #require(GPUContext.shared)
        let image = try Self.image(rgba: [255, 0, 0, 255, 0, 0, 255, 255], width: 1, height: 2)

        let base = try context.texture(width: 1, height: 2) { bitmap in
            bitmap.draw(image, in: CGRect(x: 0, y: 0, width: 1, height: 2))
        }
        await waitForGPU(on: context)

        let expected: [UInt8] = [0, 0, 255, 255, 255, 0, 0, 255]
        #expect(zip(readBytes(of: base), expected).allSatisfy { abs(Int($0) - Int($1)) <= 2 })
    }

    /// A Material reads the Base as straight alpha. Premultiplied, a half-transparent red would read as dark red.
    /// Half alpha rounds the premultiplied 8-bit P3 bytes, and the sRGB conversion widens that near zero.
    @Test func baseHoldsStraightAlpha() async throws {
        let context = try #require(GPUContext.shared)
        let image = try Self.image(rgba: [255, 0, 0, 128], width: 1, height: 1)

        let base = try context.texture(width: 1, height: 1) { bitmap in
            bitmap.draw(image, in: CGRect(x: 0, y: 0, width: 1, height: 1))
        }
        await waitForGPU(on: context)

        let expected: [UInt8] = [0, 0, 255, 128]
        #expect(zip(readBytes(of: base), expected).allSatisfy { abs(Int($0) - Int($1)) <= 5 })
    }

    /// A Material reads an image argument's channels as floats from 0 to 1, in the image's own order.
    @Test func imageArgumentKeepsTheChannelsTheShaderReads() throws {
        let image = try Self.image(rgba: [255, 0, 51, 255, 0, 102, 255, 255], width: 2, height: 1)

        let values = try image.floatChannels(2)

        #expect(values.count == 4)
        #expect(zip(values, [1, 0, 0, 0.4]).allSatisfy { abs($0 - $1) < 0.002 })
    }
}

private extension TexturePixelsTests {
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
}
