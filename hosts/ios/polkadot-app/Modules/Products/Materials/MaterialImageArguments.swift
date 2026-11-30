import CoreGraphics
import Foundation
import ImageIO
import TrUAPIHost

/// Fetches the bytes an image argument names. Throws when they cannot be had.
protocol MaterialImageLoaderProtocol: Sendable {
    func bytes(for source: ImageSource) async throws -> Data
}

/// One image argument, decoded, and the channels its parameter reads.
struct MaterialImage {
    let image: CGImage
    let channels: Int
}

/// An image argument that cannot be drawn. `layer` is the index, in drawing order, of the layer it fills.
struct MaterialImageFailure: Error, Equatable {
    let layer: Int
    let reason: MaterialFailure
}

/// A node's image arguments, by layer index and then by argument index.
typealias MaterialImages = [Int: [UInt32: MaterialImage]]

enum MaterialImageArguments {
    /// Loads, checks and decodes every image argument of `layers`, stopping at the first that fails.
    static func load(_ layers: [ReadyLayer], loader: MaterialImageLoaderProtocol) async throws -> MaterialImages {
        var images: MaterialImages = [:]
        for (layerIndex, layer) in layers.enumerated() {
            for (position, argument) in layer.args.enumerated() {
                guard let sampled = argument.sampledImage, case let .source(source) = sampled.image else { continue }
                let image = try await decoded(source, loader: loader, layer: layerIndex)
                images[layerIndex, default: [:]][UInt32(position)] = MaterialImage(
                    image: image,
                    channels: sampled.channels
                )
            }
        }
        return images
    }
}

extension Parameter {
    /// The image a sampler parameter names, and how many channels its shader reads.
    var sampledImage: (image: ImageRef, channels: Int)? {
        switch self {
        case let .samplerFloat(image):
            (image, 1)
        case let .samplerVec2(image):
            (image, 2)
        case let .samplerVec3(image):
            (image, 3)
        case let .samplerVec4(image):
            (image, 4)
        case .float,
             .vec2,
             .vec3,
             .vec4:
            nil
        }
    }
}

private extension MaterialImageArguments {
    static func decoded(
        _ source: ImageSource,
        loader: MaterialImageLoaderProtocol,
        layer: Int
    ) async throws -> CGImage {
        let bytes: Data
        do {
            bytes = try await loader.bytes(for: source)
        } catch {
            try Task.checkCancellation()
            throw MaterialImageFailure(layer: layer, reason: .notFound)
        }
        try Task.checkCancellation()
        if let reason = checkMaterialImage(bytes: bytes) {
            throw MaterialImageFailure(layer: layer, reason: reason)
        }
        guard
            let imageSource = CGImageSourceCreateWithData(bytes as CFData, nil),
            let image = CGImageSourceCreateImageAtIndex(imageSource, 0, nil)
        else { throw MaterialImageFailure(layer: layer, reason: .invalidStack) }
        return image
    }
}
