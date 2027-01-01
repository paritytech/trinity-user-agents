import Foundation
import GPURendering
import Metal
import Testing
import UIKit

@testable import Materials

/// One 2048 px image takes 64 MB, so cards that draw the same image must share its texture, and it must go with the
/// last of them.
@Suite("Material texture cache", .timeLimit(.minutes(2)))
struct MaterialTextureCacheTests {
    private let cache = MaterialTextureCache()

    @Test func cardsThatDrawTheSameBytesShareOneTexture() async throws {
        let context = try #require(GPUContext.shared)
        let bytes = try image(.red)

        async let first = cache.texture(bytes: bytes, channels: 4, context: context)
        async let second = cache.texture(bytes: bytes, channels: 3, context: context)
        let concurrent = try await (first, second)
        let later = try await cache.texture(bytes: bytes, channels: 4, context: context)

        #expect(concurrent.0 === concurrent.1)
        #expect(later === concurrent.0)
    }

    @Test func otherBytesOrChannelsGetTheirOwnTexture() async throws {
        let context = try #require(GPUContext.shared)
        let red = try await cache.texture(bytes: image(.red), channels: 4, context: context)
        let blue = try await cache.texture(bytes: image(.blue), channels: 4, context: context)
        let mask = try await cache.texture(bytes: image(.red), channels: 1, context: context)

        #expect(red !== blue)
        #expect([red, blue, mask].map(\.pixelFormat) == [.rgba32Float, .rgba32Float, .r32Float])
    }

    @Test func theTextureGoesWithItsLastHolder() async throws {
        let context = try #require(GPUContext.shared)
        var held: MTLTexture? = try await cache.texture(bytes: image(.red), channels: 4, context: context)
        weak let released = held
        #expect(released != nil)

        held = nil

        #expect(released == nil)
    }

    @Test func aCancelledCardLeavesTheTextureToTheOthers() async throws {
        let context = try #require(GPUContext.shared)
        let bytes = try image(.red)
        let cancelled = Task { [cache] in try await cache.texture(bytes: bytes, channels: 4, context: context) }
        async let waiting = cache.texture(bytes: bytes, channels: 4, context: context)

        cancelled.cancel()

        #expect(try await waiting.width == 2)
    }

    private func image(_ color: UIColor) throws -> Data {
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        return UIGraphicsImageRenderer(size: CGSize(width: 2, height: 2), format: format).pngData { context in
            color.setFill()
            context.fill(CGRect(x: 0, y: 0, width: 2, height: 2))
        }
    }
}
