import BulletinChain
import Foundation
import GPURendering
import IssueMonitoring
import Materials
import Observation
import PolkadotUI
import Products
import SubstrateSdk
import TrUAPIHost

/// Fetches one face file and draws it, with nothing else in the way.
///
/// This is the loop for working on a face: no worker, no manifest, no product.
/// A face that is refused shows the decoder's own message, because that message
/// is the one that says what is wrong with the file. Its Materials draw as a
/// Pocket card's do.
@Observable
@MainActor
final class DebugPocketFacePreviewViewModel {
    #if targetEnvironment(simulator)
        private static let defaultURL = "http://localhost:5173/many-images.json"
    #else
        private static let defaultURL = "http://192.168.2.157:5173/many-images.json"
    #endif

    var url = DebugPocketFacePreviewViewModel.defaultURL
    private(set) var face: CustomMessageWidgetNode?
    private(set) var refusal: String?
    private(set) var isLoading = false
    // Counts draws, so drawing an unchanged face again still reloads its images.
    private(set) var draws = 0
    private(set) var materialsFace: MaterialsFace?
    private(set) var keepLog: [String] = []

    private var drawnURL: URL?

    /// Resolves images against the face that was drawn, not the address being typed.
    var imageResolver: WidgetImageResolver? {
        drawnURL.map(DebugPocketFacePreviewImages.resolver(faceURL:))
    }

    /// The kept materials, then each node's state, compile times and GPU times.
    var materialLines: [String] {
        guard let materialsFace else { return keepLog }
        let nodes = materialsFace.materials?.nodes ?? []
        let nodeLines = nodes.indices.flatMap { materialsFace.debugLines(forNode: $0) }
        let seed = materialsFace.materials.map { ["noise seed: \($0.noiseSeed)"] } ?? []
        return keepLog + nodeLines + seed + materialsFace.log
    }

    private let fetch: @Sendable (URL, Int) async throws -> Data
    private let runtimeProvider: TrUAPIHostRuntimeProviding?
    private let gpuContext: GPUContextProtocol?
    private let textureCache: MaterialTextureCache
    private let noiseCache: MaterialNoiseCache?

    init(
        // The face is edited between draws, so the app's HTTP cache must not answer for the server.
        fetch: @escaping @Sendable (URL, Int) async throws -> Data = { url, maxBytes in
            try await PocketPreviewFetch.read(
                URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData),
                maxBytes: maxBytes
            )
        },
        runtimeProvider: TrUAPIHostRuntimeProviding? = RootDependencyLocator.getDependency(),
        gpuContext: GPUContextProtocol? = GPUContext.shared,
        textureCache: MaterialTextureCache = .shared,
        noiseCache: MaterialNoiseCache? = MaterialNoiseCache.shared
    ) {
        self.fetch = fetch
        self.runtimeProvider = runtimeProvider
        self.gpuContext = gpuContext
        self.textureCache = textureCache
        self.noiseCache = noiseCache
    }

    func stop() {
        materialsFace = nil
    }

    func load() async {
        guard let address = URL(string: url) else {
            show(refusal: "'\(url)' is not an address")
            return
        }

        isLoading = true
        defer { isLoading = false }
        keepLog = []

        do {
            let data = try await fetch(address, PocketPreviewLoader.maxBytes)
            guard let json = String(bytes: data, encoding: .utf8) else {
                throw DebugPocketFacePreviewError.notUtf8
            }
            let tree = try parseRendererNodeJson(json: json)
            refusal = nil
            await keepMaterials(of: tree, faceURL: address)
            drawMaterials(of: tree, faceURL: address)
            face = tree.toWidgetNode()
            drawnURL = address
            draws += 1
        } catch {
            show(refusal: "\(error)")
        }
    }

    private func show(refusal message: String) {
        refusal = message
        face = nil
        materialsFace = nil
    }
}

private extension DebugPocketFacePreviewViewModel {
    static let maxMaterialBytes = 64 * 1_024

    /// Keeps each material the face uses from the face's own `materials` folder. A material that cannot be fetched
    /// is logged and skipped, and the core then falls back to Bulletin for it.
    func keepMaterials(of tree: RendererNode, faceURL: URL) async {
        guard let runtimeProvider else {
            keepLog.append("keep: \(DebugPocketFacePreviewError.noRuntime)")
            return
        }
        for material in tree.materialIDs {
            let hex = material.toHex()
            let materialURL = faceURL.deletingLastPathComponent()
                .appendingPathComponent("materials/\(hex).material")
            let text: Data
            do {
                text = try await fetch(materialURL, Self.maxMaterialBytes)
            } catch {
                keepLog.append("fetch \(hex.prefix(8)): \(error)")
                continue
            }
            do {
                _ = try await runtimeProvider.sharedRuntime().keepMaterial(text: text)
                keepLog.append("kept \(hex.prefix(8))")
            } catch {
                keepLog.append("keep \(hex.prefix(8)): \(error)")
            }
        }
    }

    func drawMaterials(of tree: RendererNode, faceURL: URL) {
        guard let runtimeProvider, let gpuContext, let noiseCache else {
            materialsFace = nil
            keepLog.append("materials: no runtime or no Metal device")
            return
        }
        let materialsFace = MaterialsFace(
            context: .pocketCard(cardId: "preview"),
            resolver: CoreMaterialsResolver(runtimeProvider: runtimeProvider),
            gpuContext: gpuContext,
            imageLoader: DebugPocketFacePreviewMaterialImages(faceURL: faceURL, fetch: fetch),
            textureCache: textureCache,
            noiseCache: noiseCache,
            logger: Logger.shared,
            recorder: IssueMonitoringFactory.createHostEventRecorder(),
            baseScheduler: .shared
        )
        materialsFace.show(tree)
        self.materialsFace = materialsFace
    }
}

private extension RendererNode {
    var materialIDs: [Bytes32] {
        switch self {
        case let .materials(props, children):
            props.layers.map(\.material) + children.flatMap(\.materialIDs)
        case let .touch(_, children),
             let .box(_, _, children),
             let .column(_, _, children),
             let .row(_, _, children),
             let .text(_, _, children),
             let .button(_, _, children):
            children.flatMap(\.materialIDs)
        case .nil,
             .string,
             .image,
             .spacer,
             .textField:
            []
        }
    }
}

private extension NodeMaterials {
    var debugSummary: String {
        switch self {
        case .loading:
            "loading"
        case let .ready(layers):
            "ready, \(layers.count) layers"
        case let .plain(reason):
            "plain, \(reason)"
        }
    }
}

private extension GPUFrameStats {
    var debugSummary: String {
        "GPU ms over \(frames) frames: min \(minimum.formatted(fractionDigits: 2)), "
            + "median \(median.formatted(fractionDigits: 2)), max \(maximum.formatted(fractionDigits: 2)); "
            + "cap \(framesPerSecond) fps, scale \(resolutionScale.formatted())"
    }
}

private extension Double {
    func formatted(fractionDigits: Int) -> String {
        formatted(.number.precision(.fractionLength(fractionDigits)))
    }
}

private extension MaterialsFace {
    func debugLines(forNode index: Int) -> [String] {
        guard let node = materials?.nodes[index] else { return [] }
        var lines = ["node \(index): \(node.debugSummary)"]
        let milliseconds = renderer(at: index, childrenSettled: true)?.compileMilliseconds ?? []
        for (layer, duration) in milliseconds.enumerated() {
            lines.append("node \(index) compile layer \(layer): \(duration.formatted(fractionDigits: 1)) ms")
        }
        if let stats = gpuStats[index] {
            lines.append("node \(index) \(stats.debugSummary)")
        }
        return lines
    }
}

/// Where a previewed face's images come from. The developer serves the folder that becomes the worker archive, so an
/// archive image is read from the face's server.
enum DebugPocketFacePreviewImages {
    static func resolver(faceURL: URL) -> WidgetImageResolver {
        let gateway = HexToCIDConverter()

        return .cached(
            // Drawing again is how an edited image is picked up, so no cache answers for the dev server. A CID names
            // content that never changes, so Bulletin images keep the cache.
            options: { source in
                guard case .archive = source else { return [] }
                return [.forceRefresh]
            },
            locate: { source in url(for: source, faceURL: faceURL, gateway: { gateway.ipfsURL(cid: $0) }) }
        )
    }

    /// Reads an archive path as a card does: a file name under the archive root, where a path that climbs above the
    /// root is refused and every other segment is literal. Resolving it as a URL instead would let `..`, a full
    /// address or `?` reach files and servers a card never could.
    static func url(
        for source: CustomMessageWidgetNode.ImageSource,
        faceURL: URL,
        gateway: (String) -> URL?
    ) -> URL? {
        switch source {
        case let .bulletin(cid):
            return gateway(cid)
        case let .archive(path):
            var segments: [String] = []
            for segment in path.split(separator: "/", omittingEmptySubsequences: false) {
                switch segment {
                case "",
                     ".":
                    continue
                case "..":
                    guard segments.popLast() != nil else { return nil }
                default:
                    segments.append(String(segment))
                }
            }

            var components = URLComponents()
            components.scheme = faceURL.scheme
            components.host = faceURL.host()
            components.port = faceURL.port
            components.percentEncodedPath = "/" + segments.map(encoded).joined(separator: "/")
            return components.url
        }
    }

    private static func encoded(_ segment: String) -> String {
        let literal = CharacterSet.urlPathAllowed.subtracting(CharacterSet(charactersIn: "/"))
        return segment.addingPercentEncoding(withAllowedCharacters: literal) ?? segment
    }
}

/// A previewed face's image arguments, read from where its image nodes are read.
struct DebugPocketFacePreviewMaterialImages: MaterialImageLoaderProtocol {
    /// A 2048 pixel square image, uncompressed.
    private static let maxBytes = 16 * 1_024 * 1_024

    let faceURL: URL
    let fetch: @Sendable (URL, Int) async throws -> Data

    func bytes(for source: ImageSource) async throws -> Data {
        let widgetSource: CustomMessageWidgetNode.ImageSource
        switch source {
        case let .bulletin(cid):
            widgetSource = .bulletin(cid: cid)
        case let .archive(path):
            widgetSource = .archive(path: path)
        case let .inline(bytes):
            return bytes
        }
        let gateway = HexToCIDConverter()
        let url = DebugPocketFacePreviewImages.url(for: widgetSource, faceURL: faceURL) { gateway.ipfsURL(cid: $0) }
        guard let url else { throw MaterialImageLoaderError.notReachable(source) }
        return try await fetch(url, Self.maxBytes)
    }
}

/// The one refusal this screen owns. Everything else it shows comes from
/// the core reading the face.
enum DebugPocketFacePreviewError: Error, CustomStringConvertible {
    case notUtf8
    case noRuntime

    var description: String {
        switch self {
        case .notUtf8:
            "the file is not UTF-8"
        case .noRuntime:
            "the TrUAPI runtime is not available"
        }
    }
}
