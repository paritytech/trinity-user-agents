import Foundation
import Metal
import TrUAPIHost

/// Fetches the bytes an image argument names. Throws when they cannot be had.
public protocol MaterialImageLoaderProtocol: Sendable {
    func bytes(for source: ImageSource) async throws -> Data
}

/// An image argument that cannot be drawn. `layer` is the index, in drawing order, of the layer it fills. `underlying`
/// is the loader error behind a `notFound`, kept for the log and left out of equality.
struct MaterialImageFailure: Error, Equatable, CustomStringConvertible {
    let layer: Int
    let reason: MaterialFailure
    let underlying: Error?

    init(layer: Int, reason: MaterialFailure, underlying: Error? = nil) {
        self.layer = layer
        self.reason = reason
        self.underlying = underlying
    }

    static func == (lhs: MaterialImageFailure, rhs: MaterialImageFailure) -> Bool {
        lhs.layer == rhs.layer && lhs.reason == rhs.reason
    }

    var description: String {
        guard let underlying else { return "layer \(layer): \(reason)" }
        return "layer \(layer): \(reason), loader error: \(underlying)"
    }
}

/// The textures of a node's image arguments, by layer index and then by argument index.
typealias MaterialImages = [Int: [UInt32: MTLTexture]]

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
             .vec4,
             .touch,
             .touchState,
             .elapsed,
             .replay:
            nil
        }
    }
}

struct ImageArgument {
    let layer: Int
    let position: UInt32
    let source: ImageSource
    let channels: Int
}

extension [ReadyLayer] {
    /// Every image argument that names a source, in drawing order.
    func imageArguments() -> [ImageArgument] {
        var arguments: [ImageArgument] = []
        for (layerIndex, layer) in enumerated() {
            for (position, argument) in layer.args.enumerated() {
                guard let sampled = argument.sampledImage, case let .source(source) = sampled.image else { continue }
                arguments.append(ImageArgument(
                    layer: layerIndex,
                    position: UInt32(position),
                    source: source,
                    channels: sampled.channels
                ))
            }
        }
        return arguments
    }
}
