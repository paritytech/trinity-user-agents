import Foundation
import GPURendering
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

extension [ReadyLayer] {
    /// The texture of every image argument, from `cache`. Each distinct source loads once, concurrently. Then the first
    /// argument in drawing order whose source failed throws, and after those the lowest layer whose upload failed.
    func materialImages(
        loader: MaterialImageLoaderProtocol,
        cache: MaterialImageCache,
        context: GPUContextProtocol
    ) async throws -> MaterialImages {
        let loads = try await loadImages(
            of: Dictionary(grouping: imageArguments(), by: \.source),
            loader: loader,
            cache: cache,
            context: context
        )
        try Task.checkCancellation()
        var images: MaterialImages = [:]
        var failures: [(argument: ImageArgument, reason: MaterialFailure, underlying: Error?)] = []
        var uploadFailures: [MaterialLayerFailure] = []
        for load in loads {
            switch load.outcome {
            case let .loaded(textures):
                for argument in load.arguments {
                    images[argument.layer, default: [:]][argument.position] = textures[argument.channels]
                }
            case let .uploadFailed(error):
                uploadFailures += load.arguments.map { MaterialLayerFailure(layer: $0.layer, cause: error) }
            case let .failed(reason, underlying):
                failures += load.arguments.map { (argument: $0, reason: reason, underlying: underlying) }
            }
        }
        let firstFailure = failures.min { lhs, rhs in
            (lhs.argument.layer, lhs.argument.position) < (rhs.argument.layer, rhs.argument.position)
        }
        if let firstFailure {
            throw MaterialImageFailure(
                layer: firstFailure.argument.layer,
                reason: firstFailure.reason,
                underlying: firstFailure.underlying
            )
        }
        if let lowestUploadFailure = uploadFailures.min(by: { $0.layer < $1.layer }) {
            throw lowestUploadFailure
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
             .vec4,
             .touch,
             .touchState,
             .elapsed,
             .replay:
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
    /// By the number of channels read.
    case loaded([Int: MTLTexture])
    case failed(MaterialFailure, underlying: Error? = nil)
    case uploadFailed(Error)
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
        loader: MaterialImageLoaderProtocol,
        cache: MaterialImageCache,
        context: GPUContextProtocol
    ) async throws -> [ImageLoad] {
        try await withThrowingTaskGroup(of: ImageLoad.self) { group in
            for (source, arguments) in argumentsBySource {
                group.addTask {
                    let outcome = try await source.textures(
                        channels: Set(arguments.map(\.channels)),
                        loader: loader,
                        cache: cache,
                        context: context
                    )
                    return ImageLoad(arguments: arguments, outcome: outcome)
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
    func textures(
        channels: Set<Int>,
        loader: MaterialImageLoaderProtocol,
        cache: MaterialImageCache,
        context: GPUContextProtocol
    ) async throws -> ImageOutcome {
        let bytes: Data
        do {
            bytes = try await loader.bytes(for: self)
        } catch {
            try Task.checkCancellation()
            return .failed(.notFound, underlying: error)
        }
        try Task.checkCancellation()
        var textures: [Int: MTLTexture] = [:]
        do {
            for count in channels {
                textures[count] = try await cache.texture(bytes: bytes, channels: count, context: context)
            }
        } catch let refusal as MaterialImageRefusal {
            return .failed(refusal.reason)
        } catch {
            return .uploadFailed(error)
        }
        return .loaded(textures)
    }
}
