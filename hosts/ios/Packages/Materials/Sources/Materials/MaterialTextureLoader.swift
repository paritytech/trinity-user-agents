import Foundation
import GPURendering
import Metal
import TrUAPIHost

/// Turns the image an argument names into textures: `imageLoader` fetches its bytes and `cache` shares their textures.
struct MaterialTextureLoader {
    let imageLoader: MaterialImageLoaderProtocol
    let cache: MaterialTextureCache
    let context: GPUContextProtocol

    /// The texture of every image argument of `layers`. Each distinct source loads once, concurrently. Then the first
    /// argument in drawing order whose source failed throws, and after those the lowest layer whose upload failed.
    func images(for layers: [ReadyLayer]) async throws -> MaterialImages {
        let loads = try await loadImages(of: Dictionary(grouping: layers.imageArguments(), by: \.source))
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

private enum MaterialTextureOutcome {
    /// By the number of channels read.
    case loaded([Int: MTLTexture])
    case failed(MaterialFailure, underlying: Error? = nil)
    case uploadFailed(Error)
}

/// One source's outcome and every argument that names it, in drawing order.
private struct ImageLoad {
    let arguments: [ImageArgument]
    let outcome: MaterialTextureOutcome
}

private extension MaterialTextureLoader {
    func loadImages(of argumentsBySource: [ImageSource: [ImageArgument]]) async throws -> [ImageLoad] {
        try await withThrowingTaskGroup(of: ImageLoad.self) { group in
            for (source, arguments) in argumentsBySource {
                group.addTask {
                    let outcome = try await load(source, channels: Set(arguments.map(\.channels)))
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

    /// One texture of `source` for each number of channels in `channels`. Throws only when cancelled.
    func load(_ source: ImageSource, channels: Set<Int>) async throws -> MaterialTextureOutcome {
        let bytes: Data
        do {
            bytes = try await imageLoader.bytes(for: source)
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
