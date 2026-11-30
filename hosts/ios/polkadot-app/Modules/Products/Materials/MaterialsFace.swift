import Foundation
import GPURendering
import IssueMonitoring
import Observation
import TrUAPIHost

/// The Materials of one drawn face: the core's resolution of its tree, a prepared renderer for each node whose
/// layers compiled, and the reports that send a node Plain.
@Observable
@MainActor
final class MaterialsFace {
    private static let logLimit = 20

    let gpuContext: GPUContextProtocol
    /// Bumped for every new tree, so a node's Base is snapshotted again even when its layers are unchanged.
    private(set) var treeRevision = 0
    private(set) var materials: ResolvedMaterials?
    private(set) var log: [String] = []
    private(set) var gpuStats: [Int: GPUFrameStats] = [:]

    private let context: RenderContext
    private let runtimeProvider: TrUAPIHostRuntimeProviding
    private let imageLoader: MaterialImageLoaderProtocol
    private let noiseCache: MaterialNoiseCache
    private let recorder: any HostEventRecording
    @ObservationIgnored private var resolution: MaterialsResolution?
    @ObservationIgnored private var resolutionTask: Task<Void, Never>?
    private var prepared: [Int: PreparedNode] = [:]
    @ObservationIgnored private var reportedNodes: Set<Int> = []

    init(
        context: RenderContext,
        runtimeProvider: TrUAPIHostRuntimeProviding,
        gpuContext: GPUContextProtocol,
        imageLoader: MaterialImageLoaderProtocol,
        noiseCache: MaterialNoiseCache,
        recorder: any HostEventRecording = NoopHostEventRecorder()
    ) {
        self.context = context
        self.runtimeProvider = runtimeProvider
        self.gpuContext = gpuContext
        self.imageLoader = imageLoader
        self.noiseCache = noiseCache
        self.recorder = recorder
    }

    isolated deinit {
        resolutionTask?.cancel()
        resolution?.cancel()
        prepared.values.forEach { $0.task?.cancel() }
    }

    /// Follows `tree` in place of the tree followed so far.
    func show(_ tree: RendererNode) {
        let replaced = resolution
        do {
            let resolution = try runtimeProvider.sharedRuntime().resolveMaterials(
                tree: tree,
                context: context,
                floatFilterable: gpuContext.device.supports32BitFloatFiltering
            )
            follow(resolution)
        } catch {
            appendLog("resolve: \(error)")
            stopFollowing()
        }
        // The core keeps what it loaded for the old tree only while a resolution holds it.
        replaced?.cancel()
        treeRevision += 1
    }

    func model(at index: Int, childImagesLoaded: Bool) -> MaterialsNodeModel {
        let nodes = materials?.nodes ?? []
        return MaterialsNodeModel(
            node: nodes.indices.contains(index) ? nodes[index] : nil,
            context: context,
            compile: prepared[index]?.compile ?? .notStarted,
            childImagesLoaded: childImagesLoaded
        )
    }

    /// The renderer for node `index`, once its image arguments loaded and its layers compiled, and only while the
    /// node draws them.
    func renderer(at index: Int, childImagesLoaded: Bool) -> MaterialStackRenderer? {
        guard case .layers = model(at: index, childImagesLoaded: childImagesLoaded).draw else { return nil }
        return prepared[index]?.renderer
    }

    func record(_ stats: GPUFrameStats, at index: Int) {
        gpuStats[index] = stats
    }

    /// Draws node `index` Plain while it keeps these layers, because its surface stayed over the GPU budget.
    func fallBackOverBudget(at index: Int) {
        guard prepared[index]?.compile == .ready else { return }
        prepared[index]?.compile = .overBudget
        prepared[index]?.renderer = nil
        reportFailures()
    }
}

extension MaterialsFace {
    /// A Pocket card's face, or nil where Materials cannot draw, which leaves every Materials node Plain.
    static func pocketCard(cardId: String, images: ProductImageResolver?, privileged: Bool) -> MaterialsFace? {
        guard let runtimeProvider: TrUAPIHostRuntimeProviding = RootDependencyLocator.getDependency(),
              let gpuContext = GPUContext.shared,
              let noiseCache = MaterialNoiseCache.shared
        else { return nil }
        return MaterialsFace(
            context: .pocketCard(cardId: cardId),
            runtimeProvider: runtimeProvider,
            gpuContext: gpuContext,
            imageLoader: PocketMaterialImageLoader(
                runtimeProvider: runtimeProvider,
                images: images,
                privileged: privileged
            ),
            noiseCache: noiseCache,
            recorder: IssueMonitoringFactory.createHostEventRecorder()
        )
    }
}

/// One node's layers and how far compiling them got.
private struct PreparedNode {
    let layers: [ReadyLayer]
    let noiseSeed: UInt32
    var compile: MaterialsCompileState = .notStarted
    var renderer: MaterialStackRenderer?
    var task: Task<Void, Never>?
}

private extension MaterialsFace {
    func follow(_ resolution: MaterialsResolution) {
        resolutionTask?.cancel()
        self.resolution = resolution
        reportedNodes = []
        resolutionTask = Task { [resolved = resolution.resolved, weak self] in
            for await materials in resolved {
                self?.apply(materials)
            }
        }
    }

    func stopFollowing() {
        resolutionTask?.cancel()
        resolutionTask = nil
        resolution = nil
        apply(nil)
    }

    func apply(_ materials: ResolvedMaterials?) {
        self.materials = materials
        let nodes = materials?.nodes ?? []
        for index in prepared.keys where !nodes.indices.contains(index) {
            drop(at: index)
        }
        for (index, node) in nodes.enumerated() {
            prepareIfNeeded(node, at: index, noiseSeed: materials?.noiseSeed ?? 0)
        }
        reportFailures()
    }

    /// Compiles a ready node's layers once. The same layers again keep their renderer.
    func prepareIfNeeded(_ node: NodeMaterials, at index: Int, noiseSeed: UInt32) {
        guard context.drawsMaterials, case let .ready(layers) = node, !layers.isEmpty else {
            drop(at: index)
            return
        }
        if let current = prepared[index], current.layers == layers, current.noiseSeed == noiseSeed { return }

        drop(at: index)
        var preparing = PreparedNode(layers: layers, noiseSeed: noiseSeed)
        preparing.task = Task { [weak self] in
            await self?.prepare(layers: layers, noiseSeed: noiseSeed, at: index)
        }
        prepared[index] = preparing
    }

    func prepare(layers: [ReadyLayer], noiseSeed: UInt32, at index: Int) async {
        let compile: MaterialsCompileState
        var renderer: MaterialStackRenderer?
        do {
            let images = try await MaterialImageArguments.load(layers, loader: imageLoader)
            let stack = MaterialStackRenderer(
                layers: layers,
                noiseSeed: noiseSeed,
                images: images,
                noiseCache: noiseCache
            )
            try await stack.prepare(context: gpuContext)
            renderer = stack
            compile = .ready
        } catch is CancellationError {
            return
        } catch {
            appendLog("node \(index) compile: \(error)")
            compile = Self.compileState(failingWith: error)
        }
        guard prepared[index]?.layers == layers, prepared[index]?.noiseSeed == noiseSeed else { return }
        prepared[index]?.compile = compile
        prepared[index]?.renderer = renderer
        prepared[index]?.task = nil
        reportFailures()
    }

    static func compileState(failingWith error: Error) -> MaterialsCompileState {
        if let image = error as? MaterialImageFailure {
            return .imageFailed(layer: image.layer, reason: image.reason)
        }
        return .failed(layer: (error as? MaterialLayerFailure)?.layer ?? 0)
    }

    func appendLog(_ line: String) {
        Logger.shared.warning("Materials \(line)")
        log = Array((log + [line]).suffix(Self.logLimit))
    }

    func drop(at index: Int) {
        prepared.removeValue(forKey: index)?.task?.cancel()
    }

    /// Reports each node once per resolution: the core answers by drawing it Plain, which reports nothing more.
    func reportFailures() {
        guard let resolution, let nodeCount = materials?.nodes.count else { return }
        for index in 0 ..< nodeCount where !reportedNodes.contains(index) {
            // A report never waits for images, so whether they loaded does not change it.
            guard let report = model(at: index, childImagesLoaded: false).report else { continue }
            reportedNodes.insert(index)
            resolution.report(node: UInt32(index), material: report.material, reason: report.reason)
            recordPlain(report)
        }
    }

    func recordPlain(_ report: MaterialsNodeModel.Report) {
        recorder.record(
            MaterialsNodePlainEvent(reason: report.reason, context: context, material: report.material)
                .hostEvent(origin: .current, monotonicMilliseconds: HostEventClock.monotonicMilliseconds())
        )
    }
}
