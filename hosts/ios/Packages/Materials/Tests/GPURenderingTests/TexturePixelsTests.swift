import CoreGraphics
import Foundation
import Testing
@testable import GPURendering

@Suite("Texture pixels")
struct TexturePixelsTests {
    /// A Material samples the Base with row 0 at the top. A flipped bitmap would draw the Base upside down.
    @Test func baseKeepsTheTopRowFirst() throws {
        let image = try Self.image(rgba: [255, 0, 0, 255, 0, 0, 255, 255], width: 1, height: 2)

        let colorSpace = try #require(CGColorSpace(name: CGColorSpace.sRGB))
        let bytes = try GPUContext.straightBGRA(width: 1, height: 2, colorSpace: colorSpace) { bitmap in
            bitmap.draw(image, in: CGRect(x: 0, y: 0, width: 1, height: 2))
        }

        #expect(bytes == [0, 0, 255, 255, 255, 0, 0, 255])
    }

    /// A Material reads the Base as straight alpha. Premultiplied, a half-transparent red would read as dark red.
    @Test func baseHoldsStraightAlpha() throws {
        let image = try Self.image(rgba: [255, 0, 0, 128], width: 1, height: 1)

        let colorSpace = try #require(CGColorSpace(name: CGColorSpace.sRGB))
        let bytes = try GPUContext.straightBGRA(width: 1, height: 1, colorSpace: colorSpace) { bitmap in
            bitmap.draw(image, in: CGRect(x: 0, y: 0, width: 1, height: 1))
        }

        #expect(bytes == [0, 0, 255, 128])
    }

    /// A Material reads an image argument's channels as floats from 0 to 1, in the image's own order.
    @Test func imageArgumentKeepsTheChannelsTheShaderReads() throws {
        let image = try Self.image(rgba: [255, 0, 51, 255, 0, 102, 255, 255], width: 2, height: 1)

        let values = try GPUContext.floatChannels(2, from: image)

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
