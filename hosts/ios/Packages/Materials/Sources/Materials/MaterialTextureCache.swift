import CryptoKit
import Foundation
import FoundationExt
import GPURendering
import ImageIO
import Metal
import TrUAPIHost

/// Image bytes the core refuses, or that do not decode.
struct MaterialImageRefusal: Error {
    let reason: MaterialFailure
}

/// Shares one texture between all cards that draw the same image. A texture lives only while a renderer holds it.
public actor MaterialTextureCache {
    public static let shared = MaterialTextureCache()

    public init() {}

    /// Two products can use one archive path for different images, so the content names the texture.
    fileprivate struct Key: Hashable {
        let digest: SHA256Digest
        let channels: Int
    }

    private var textures: [Key: WeakBox<MTLTexture>] = [:]
    private var loading: [Key: Task<MTLTexture, Error>] = [:]

    /// The texture of the encoded image in `bytes`, for a parameter that reads `channels` channels.
    nonisolated func texture(bytes: Data, channels: Int, context: GPUContextProtocol) async throws -> MTLTexture {
        // Three channels are kept in a four-channel texture.
        let key = Key(digest: SHA256.hash(data: bytes), channels: channels == 3 ? 4 : channels)
        return try await texture(key: key, bytes: bytes, context: context)
    }
}

private extension MaterialTextureCache {
    func texture(key: Key, bytes: Data, context: GPUContextProtocol) async throws -> MTLTexture {
        if let held = textures[key]?.value { return held }
        if let started = loading[key] { return try await started.value }
        textures = textures.filter { $0.value.value != nil }
        // Detached, so a card that goes away does not cancel the load for the others waiting on it.
        let task = Task.detached {
            try context.texture(floatChannels: key.channels, from: Self.decodedImage(bytes))
        }
        loading[key] = task
        defer { loading[key] = nil }
        let texture = try await task.value
        textures[key] = WeakBox(texture)
        return texture
    }

    static func decodedImage(_ bytes: Data) throws -> CGImage {
        if let reason = checkMaterialImage(bytes: bytes) {
            throw MaterialImageRefusal(reason: reason)
        }
        guard
            let imageSource = CGImageSourceCreateWithData(bytes as CFData, nil),
            let image = CGImageSourceCreateImageAtIndex(imageSource, 0, nil)
        else { throw MaterialImageRefusal(reason: .invalidStack) }
        return image
    }
}
