import BulletinChain
import CoreGraphics
import Foundation
import GPURendering
import Kingfisher
import Observation
import PolkadotUI
import Products
import SubstrateSdk
import TrUAPIHost

/// Fetches one face file and draws it, with nothing else in the way.
///
/// This is the loop for working on a face: no worker, no manifest, no product.
/// A face that is refused shows the decoder's own message, because that message
/// is the one that says what is wrong with the file.
@Observable
@MainActor
final class DebugPocketFacePreviewViewModel {
    var url = "http://127.0.0.1:5173/pocket/devicehood.json"
    private(set) var face: CustomMessageWidgetNode?
    private(set) var refusal: String?
    private(set) var isLoading = false
    // Counts draws, so drawing an unchanged face again still reloads its images.
    private(set) var draws = 0
    private(set) var materials: ResolvedMaterials? {
        didSet { materialsDidChange() }
    }

    private(set) var materialLog: [String] = []
    /// Set once its layers are compiled.
    private(set) var materialRenderer: MaterialStackRenderer?
    private(set) var baseImage: CGImage?
    var gpuStats = ""
    private(set) var isOverGPUBudget = false
    let gpuContext: GPUContextProtocol? = GPUContext.shared

    private var drawnURL: URL?
    private var resolution: MaterialsResolution?
    private var resolutionTask: Task<Void, Never>?
    private var preparedLayers: [ReadyLayer] = []
    private var preparationTask: Task<Void, Never>?

    /// Resolves images against the face that was drawn, not the address being typed.
    var imageResolver: WidgetImageResolver? {
        drawnURL.map(DebugPocketFacePreviewImages.resolver(faceURL:))
    }

    var materialStates: [String] {
        guard let materials else { return [] }
        let nodeStates = materials.nodes.enumerated().map { index, node in "node \(index): \(Self.describe(node))" }
        return nodeStates + ["noise seed: \(materials.noiseSeed)"]
    }

    private let fetch: @Sendable (URL, Int) async throws -> Data
    private let resolver: any WidgetDesignTokenResolving
    private let runtime: @Sendable () throws -> TrUAPIHostRuntime

    init(
        // The face is edited between draws, so the app's HTTP cache must not answer for the server.
        fetch: @escaping @Sendable (URL, Int) async throws -> Data = { url, maxBytes in
            try await PocketPreviewFetch.read(
                URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData),
                maxBytes: maxBytes
            )
        },
        resolver: any WidgetDesignTokenResolving = WidgetDesignTokenResolver(),
        runtime: @escaping @Sendable () throws -> TrUAPIHostRuntime = {
            guard let provider: TrUAPIHostRuntimeProviding = RootDependencyLocator.getDependency() else {
                throw DebugPocketFacePreviewError.noRuntime
            }
            return try provider.sharedRuntime()
        }
    ) {
        self.fetch = fetch
        self.resolver = resolver
        self.runtime = runtime
    }

    func stop() {
        cancelResolution()
    }

    func goPlainOverBudget() {
        isOverGPUBudget = true
        log("over GPU budget: plain")
    }

    /// The plain card, as the base the layers draw over.
    func useBase(_ image: CGImage?) {
        baseImage = image
        applyBase()
    }

    func load() async {
        guard let address = URL(string: url) else {
            show(refusal: "'\(url)' is not an address")
            return
        }

        isLoading = true
        defer { isLoading = false }
        dropResolution()

        do {
            let data = try await fetch(address, PocketPreviewLoader.maxBytes)
            guard let json = String(bytes: data, encoding: .utf8) else {
                throw DebugPocketFacePreviewError.notUtf8
            }
            let tree = try parseRendererNodeJson(json: json)
            face = tree.toWidgetNode(resolver: resolver)
            drawnURL = address
            draws += 1
            isOverGPUBudget = false
            refusal = nil
            await keepMaterials(of: tree, faceURL: address)
            resolveMaterials(of: tree)
        } catch {
            show(refusal: "\(error)")
        }
    }

    private func show(refusal message: String) {
        refusal = message
        face = nil
    }
}

private extension DebugPocketFacePreviewViewModel {
    static let maxMaterialBytes = 64 * 1_024

    func log(_ line: String) {
        materialLog.append(line)
    }

    func dropResolution() {
        cancelResolution()
        materialLog = []
    }

    /// Clearing `materials` also drops the renderer.
    func cancelResolution() {
        resolutionTask?.cancel()
        resolutionTask = nil
        resolution = nil
        materials = nil
    }

    /// Keeps each material the face uses from the face's own `materials` folder. A material the server does not
    /// have is skipped, and the core then falls back to Bulletin for it.
    func keepMaterials(of tree: RendererNode, faceURL: URL) async {
        for material in Self.materialIDs(in: tree) {
            let hex = material.toHex()
            let materialURL = faceURL.deletingLastPathComponent()
                .appendingPathComponent("materials/\(hex).material")
            guard let text = try? await fetch(materialURL, Self.maxMaterialBytes) else { continue }
            do {
                _ = try await runtime().keepMaterial(text: text)
                log("kept \(hex.prefix(8))")
            } catch {
                log("keep \(hex.prefix(8)): \(error)")
            }
        }
    }

    func resolveMaterials(of tree: RendererNode) {
        do {
            let resolution = try runtime().resolveMaterials(
                tree: tree,
                context: .pocketCard(cardId: "preview"),
                floatFilterable: false
            )
            self.resolution = resolution
            resolutionTask = Task { [resolved = resolution.resolved, weak self] in
                for await resolvedMaterials in resolved {
                    self?.materials = resolvedMaterials
                }
            }
        } catch {
            log("resolve: \(error)")
        }
    }

    /// Prepares a renderer when node 0 becomes ready with layers not yet prepared. Any other state drops it.
    func materialsDidChange() {
        guard let materials, case let .ready(layers)? = materials.nodes.first, !layers.isEmpty else {
            dropRenderer()
            return
        }
        logIgnoredNodes(materials.nodes)
        guard layers != preparedLayers else { return }
        preparedLayers = layers
        materialRenderer = nil
        preparationTask?.cancel()
        let noiseSeed = materials.noiseSeed
        preparationTask = Task { await prepareRenderer(layers: layers, noiseSeed: noiseSeed) }
    }

    func dropRenderer() {
        preparedLayers = []
        preparationTask?.cancel()
        materialRenderer = nil
    }

    func logIgnoredNodes(_ nodes: [NodeMaterials]) {
        for index in nodes.indices.dropFirst() {
            let line = "node \(index): not drawn in the preview"
            if !materialLog.contains(line) { log(line) }
        }
    }

    func prepareRenderer(layers: [ReadyLayer], noiseSeed: UInt32) async {
        guard let gpuContext else {
            log("compile: no Metal device")
            return
        }
        let renderer = MaterialStackRenderer(layers: layers, noiseSeed: noiseSeed)
        do {
            try await renderer.prepare(context: gpuContext)
            guard layers == preparedLayers else { return }
            for (index, duration) in renderer.compileMilliseconds.enumerated() {
                log("compile layer \(index): \(duration.formatted(.number.precision(.fractionLength(1)))) ms")
            }
            materialRenderer = renderer
            applyBase()
        } catch {
            guard layers == preparedLayers else { return }
            log("compile: \(error)")
            guard let failure = error as? MaterialLayerFailure, layers.indices.contains(failure.layer) else { return }
            resolution?.report(node: 0, material: layers[failure.layer].material, reason: .unsupported)
        }
    }

    func applyBase() {
        guard let materialRenderer, let baseImage else { return }
        do {
            try materialRenderer.setBase(baseImage)
        } catch {
            log("base: \(error)")
            self.baseImage = nil
        }
    }

    static func materialIDs(in node: RendererNode) -> [Bytes32] {
        switch node {
        case let .materials(props, children):
            props.layers.map(\.material) + children.flatMap(materialIDs(in:))
        case let .box(_, _, children),
             let .column(_, _, children),
             let .row(_, _, children),
             let .text(_, _, children),
             let .button(_, _, children):
            children.flatMap(materialIDs(in:))
        default:
            []
        }
    }

    static func describe(_ nodeMaterials: NodeMaterials) -> String {
        switch nodeMaterials {
        case .loading:
            "loading"
        case let .ready(layers):
            "ready, \(layers.count) layers"
        case let .plain(reason):
            "plain, \(reason)"
        }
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
