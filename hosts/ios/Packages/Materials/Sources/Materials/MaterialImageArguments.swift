import CoreGraphics
import Foundation
import ImageIO
import TrUAPIHost

/// Fetches the bytes an image argument names. Throws when they cannot be had.
public protocol MaterialImageLoaderProtocol: Sendable {
    func bytes(for source: ImageSource) async throws -> Data
}

/// One image argument, decoded, the source it was loaded from, and the channels its parameter reads.
struct MaterialImage {
    let source: ImageSource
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

extension [ReadyLayer] {
    /// Loads, checks and decodes every image argument. Each distinct source loads once, concurrently. Then the first
    /// argument in drawing order whose source failed throws.
    func materialImages(loader: MaterialImageLoaderProtocol) async throws -> MaterialImages {
        let loads = try await loadImages(of: Dictionary(grouping: imageArguments(), by: \.source), loader: loader)
        try Task.checkCancellation()
        var images: MaterialImages = [:]
        var failures: [(argument: ImageArgument, reason: MaterialFailure)] = []
        for load in loads {
            switch load.outcome {
            case let .loaded(image):
                for argument in load.arguments {
                    images[argument.layer, default: [:]][argument.position] = MaterialImage(
                        source: argument.source,
                        image: image,
                        channels: argument.channels
                    )
                }
            case let .failed(reason):
                failures += load.arguments.map { (argument: $0, reason: reason) }
            }
        }
        let firstFailure = failures.min { lhs, rhs in
            (lhs.argument.layer, lhs.argument.position) < (rhs.argument.layer, rhs.argument.position)
        }
        if let firstFailure {
            throw MaterialImageFailure(layer: firstFailure.argument.layer, reason: firstFailure.reason)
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

private struct ImageArgument {
    let layer: Int
    let position: UInt32
    let source: ImageSource
    let channels: Int
}

private enum ImageOutcome {
    case loaded(CGImage)
    case failed(MaterialFailure)
}

/// One source's outcome and every argument that names it, in drawing order.
private struct ImageLoad {
    let arguments: [ImageArgument]
    let outcome: ImageOutcome
}

private extension [ReadyLayer] {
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

    func loadImages(
        of argumentsBySource: [ImageSource: [ImageArgument]],
        loader: MaterialImageLoaderProtocol
    ) async throws -> [ImageLoad] {
        try await withThrowingTaskGroup(of: ImageLoad.self) { group in
            for (source, arguments) in argumentsBySource {
                group.addTask {
                    try await ImageLoad(arguments: arguments, outcome: source.decodedImage(loader: loader))
                }
            }
            var loads: [ImageLoad] = []
            for try await load in group {
                loads.append(load)
            }
            return loads
        }
    }
}

private extension ImageSource {
    func decodedImage(loader: MaterialImageLoaderProtocol) async throws -> ImageOutcome {
        let bytes: Data
        do {
            bytes = try await loader.bytes(for: self)
        } catch {
            try Task.checkCancellation()
            return .failed(.notFound)
        }
        try Task.checkCancellation()
        if let reason = checkMaterialImage(bytes: bytes) {
            return .failed(reason)
        }
        guard
            let imageSource = CGImageSourceCreateWithData(bytes as CFData, nil),
            let image = CGImageSourceCreateImageAtIndex(imageSource, 0, nil)
        else { return .failed(.invalidStack) }
        return .loaded(image)
    }
}
