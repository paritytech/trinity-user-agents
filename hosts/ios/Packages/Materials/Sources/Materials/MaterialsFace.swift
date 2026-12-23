import CoreGraphics
import Foundation
import GPURendering
import IssueMonitoring
import Metal
import Observation
import QuartzCore
import SDKLogger
import TrUAPIHost

/// The Materials of one drawn face: the core's resolution of its tree, a prepared renderer for each node whose
/// layers compiled, and the reports that send a node Plain.
@Observable
@MainActor
public final class MaterialsFace {
    private static let logLimit = 20

    let gpuContext: GPUContextProtocol
    let baseScheduler: MaterialsBaseScheduler
    /// Bumped for every new tree, so a node's Base is snapshotted again even when its layers are unchanged.
    private(set) var treeRevision = 0
    public private(set) var materials: ResolvedMaterials?
    public private(set) var log: [String] = []
    public private(set) var gpuStats: [Int: GPUFrameStats] = [:]

    private let context: RenderContext
    private let resolver: MaterialsResolving
    private let imageLoader: MaterialImageLoaderProtocol
    private let imageCache: MaterialImageCache
    private let noiseCache: MaterialNoiseCache
    private let logger: SDKLoggerProtocol
    private let recorder: any HostEventRecording
    @ObservationIgnored private var resolution: (any MaterialsResolutionProtocol)?
    /// The tree this face follows, or nil while it follows none.
    @ObservationIgnored public private(set) var shownTree: RendererNode?
    @ObservationIgnored private var resolutionTask: Task<Void, Never>?
    private var prepared: [Int: PreparedNode] = [:]
    @ObservationIgnored private var reportedNodes: Set<Int> = []
    @ObservationIgnored private var numbering = MaterialsNumbering()
    private var touchAreas: [Int: MaterialsTouchArea] = [:]
    private let takesTouch: Bool
    @ObservationIgnored private var pixelHolds = 0
    private let makeNativeTouchArea: @MainActor (TouchProps, CGSize) -> any NativeTouchAreaProtocol

    public init(
        context: RenderContext,
        resolver: MaterialsResolving,
        gpuContext: GPUContextProtocol,
        imageLoader: MaterialImageLoaderProtocol,
        imageCache: MaterialImageCache = .shared,
        noiseCache: MaterialNoiseCache,
        logger: SDKLoggerProtocol,
        recorder: any HostEventRecording = NoopHostEventRecorder(),
        baseScheduler: MaterialsBaseScheduler,
        takesTouch: Bool = true,
        makeNativeTouchArea: @escaping @MainActor (TouchProps, CGSize) -> any NativeTouchAreaProtocol = { props, size in
            NativeTouchArea(props: props, width: size.width, height: size.height, atSeconds: CACurrentMediaTime())
        }
    ) {
        self.context = context
        self.resolver = resolver
        self.gpuContext = gpuContext
        self.imageLoader = imageLoader
        self.imageCache = imageCache
        self.noiseCache = noiseCache
        self.logger = logger
        self.recorder = recorder
        self.baseScheduler = baseScheduler
        self.takesTouch = takesTouch
        self.makeNativeTouchArea = makeNativeTouchArea
    }

    isolated deinit {
        resolutionTask?.cancel()
        resolution?.cancel()
        prepared.values.forEach { $0.task?.cancel() }
    }

    /// Follows `tree` in place of the tree followed so far. A repeat of the tree it follows changes nothing.
    public func show(_ tree: RendererNode) {
        guard tree != shownTree || resolution == nil else { return }
        followTouch(of: tree)
        let replaced = resolution
        do {
            let resolution = try resolver.resolveMaterials(
                tree: tree,
                context: context,
                floatFilterable: gpuContext.device.supports32BitFloatFiltering
            )
            follow(resolution)
            shownTree = tree
        } catch {
            appendLog("resolve: \(error)")
            stopFollowing()
        }
        // The core keeps what it loaded for the old tree only while a resolution holds it.
        replaced?.cancel()
        treeRevision += 1
    }

    /// Keeps the face's renderers, with their images, noise and Bases, until every returned hold is released. A face
    /// nobody holds has none, and compiles its shaders ahead. Each node holds its face while on screen.
    public func holdPixels() -> MaterialsPixelHold {
        pixelHolds += 1
        prepared.keys.forEach(startPreparing)
        return MaterialsPixelHold(face: self)
    }

    fileprivate var keptTextures: [MTLTexture] {
        prepared.values.compactMap(\.renderer).flatMap(\.keptTextures)
    }

    fileprivate func releasePixelHold() {
        pixelHolds -= 1
        guard pixelHolds == 0 else { return }
        prepared.keys.forEach(releasePixels)
    }

    func model(at index: Int, childrenSettled: Bool) -> MaterialsNodeModel {
        let nodes = materials?.nodes ?? []
        return MaterialsNodeModel(
            node: nodes.indices.contains(index) ? nodes[index] : nil,
            compile: prepared[index]?.compile ?? .notStarted,
            childrenSettled: childrenSettled
        )
    }

    /// The renderer for node `index`, once its image arguments loaded and its layers compiled, and only while the
    /// node draws them.
    public func renderer(at index: Int, childrenSettled: Bool) -> MaterialStackRenderer? {
        guard case .layers = model(at: index, childrenSettled: childrenSettled).draw else { return nil }
        return prepared[index]?.renderer
    }

    /// The state of `Touch` node `index` at `size` in points, once `makeTouchArea(at:size:)` made it. Reads only, so a
    /// view body may ask.
    public func touchArea(at index: Int, size: CGSize) -> MaterialsTouchArea? {
        guard let nodeProps = touchProps(at: index, size: size),
              let kept = touchAreas[index], kept.props == nodeProps, kept.size == size
        else { return nil }
        return kept
    }

    /// Makes the state of `Touch` node `index` at `size` in points. The same node with the same props at the same size
    /// gets the same area back, across trees, so its trail and fired triggers stay. Nil for a node that takes no touch.
    public func makeTouchArea(at index: Int, size: CGSize) -> MaterialsTouchArea? {
        if let kept = touchArea(at: index, size: size) { return kept }
        guard let nodeProps = touchProps(at: index, size: size) else { return nil }
        let area = MaterialsTouchArea(native: makeNativeTouchArea(nodeProps, size), props: nodeProps, size: size)
        touchAreas[index] = area
        return area
    }

    /// The touch area Materials node `index` reads, once the `Touch` node around it has been laid out.
    func touchArea(forNode index: Int) -> MaterialsTouchArea? {
        numbering.enclosingTouch[index].flatMap { touchAreas[$0] }
    }

    func record(_ stats: GPUFrameStats, at index: Int) {
        gpuStats[index] = stats
    }

    func baseFailed(at index: Int, error: Error) {
        appendLog("node \(index) base: \(error)")
    }

    /// Draws node `index` Plain while it keeps these layers, because its surface stayed over the GPU budget.
    func fallBackOverBudget(at index: Int) {
        guard prepared[index]?.compile == .ready else { return }
        prepared[index]?.compile = .overBudget
        prepared[index]?.renderer = nil
        reportFailures()
    }
}

/// A claim on a face's pixels. Releasing it, or letting it go, frees them once no other hold remains.
@MainActor
public final class MaterialsPixelHold {
    let faceID: ObjectIdentifier
    private weak var face: MaterialsFace?

    /// What the hold keeps in memory. A face that is still loading has none yet.
    var textures: [MTLTexture] { face?.keptTextures ?? [] }

    fileprivate init(face: MaterialsFace) {
        faceID = ObjectIdentifier(face)
        self.face = face
    }

    isolated deinit {
        face?.releasePixelHold()
    }
}

/// One node's layers and how far compiling them got.
private struct PreparedNode {
    let layers: [ReadyLayer]
    let noiseSeed: UInt32
    /// The tree whose drawing last started `Elapsed`.
    var treeRevision: Int
    var compile: MaterialsCompileState = .notStarted
    var renderer: MaterialStackRenderer?
    var task: Task<Void, Never>?
    /// What the next renderer takes over from the one released while nobody held the pixels.
    var released: MaterialStackRenderer.Continuation?
}

private extension MaterialsFace {
    func touchProps(at index: Int, size: CGSize) -> TouchProps? {
        let props = numbering.touchProps
        guard props.indices.contains(index), size.width > 0, size.height > 0 else { return nil }
        return props[index]
    }

    /// Keeps the touch area of each `Touch` node whose props stay, and drops the rest. A face that takes no touch lets
    /// every `Touch` node draw its children alone.
    func followTouch(of tree: RendererNode) {
        numbering = takesTouch ? MaterialsNumbering(tree: tree) : MaterialsNumbering(tree: tree, takesTouch: [])
        let props = numbering.touchProps
        let kept = touchAreas.filter { index, area in
            props.indices.contains(index) && props[index] == area.props
        }
        guard kept.count != touchAreas.count else { return }
        touchAreas = kept
    }

    func follow(_ resolution: any MaterialsResolutionProtocol) {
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
        shownTree = nil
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

    /// Compiles a ready node's layers once. The same layers again keep their renderer, whose `Elapsed` starts again
    /// for each new tree.
    func prepareIfNeeded(_ node: NodeMaterials, at index: Int, noiseSeed: UInt32) {
        guard case let .ready(layers) = node, !layers.isEmpty else {
            drop(at: index)
            return
        }
        if let current = prepared[index], current.layers == layers, current.noiseSeed == noiseSeed {
            guard current.treeRevision != treeRevision else { return }
            current.renderer?.restartElapsed()
            prepared[index]?.released?.elapsedOrigin = nil
            prepared[index]?.treeRevision = treeRevision
            return
        }

        drop(at: index)
        prepared[index] = PreparedNode(layers: layers, noiseSeed: noiseSeed, treeRevision: treeRevision)
        if pixelHolds > 0 {
            startPreparing(at: index)
        } else {
            Task { [gpuContext] in await MaterialStackRenderer.compileAhead(layers, context: gpuContext) }
        }
    }

    func startPreparing(at index: Int) {
        guard let node = prepared[index], node.compile == .notStarted, node.task == nil else { return }
        prepared[index]?.task = Task { [weak self] in
            await self?.prepare(layers: node.layers, noiseSeed: node.noiseSeed, at: index)
        }
    }

    /// A node that failed or went over budget holds no pixels and stays as it is.
    func releasePixels(at index: Int) {
        guard var node = prepared[index], node.compile == .ready || node.compile == .notStarted else { return }
        node.task?.cancel()
        node.task = nil
        node.compile = .notStarted
        node.released = node.renderer?.continuation ?? node.released
        node.renderer = nil
        prepared[index] = node
    }

    func prepare(layers: [ReadyLayer], noiseSeed: UInt32, at index: Int) async {
        let compile: MaterialsCompileState
        var renderer: MaterialStackRenderer?
        do {
            let images = try await layers.materialImages(
                loader: imageLoader,
                cache: imageCache,
                context: gpuContext
            )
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
            guard !Task.isCancelled else { return }
            appendLog("node \(index) compile: \(error)")
            compile = MaterialsCompileState(failure: error)
        }
        guard !Task.isCancelled else { return }
        guard prepared[index]?.layers == layers, prepared[index]?.noiseSeed == noiseSeed else { return }
        if let released = prepared[index]?.released {
            renderer?.resume(released)
        }
        prepared[index]?.released = nil
        prepared[index]?.compile = compile
        prepared[index]?.renderer = renderer
        prepared[index]?.task = nil
        reportFailures()
    }

    func appendLog(_ line: String) {
        logger.warning("Materials \(line)")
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
            guard let report = model(at: index, childrenSettled: false).report else { continue }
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

private extension MaterialsCompileState {
    init(failure error: Error) {
        if let image = error as? MaterialImageFailure {
            self = .imageFailed(layer: image.layer, reason: image.reason)
        } else if let layer = error as? MaterialLayerFailure {
            self = .failed(layer: layer.layer)
        } else {
            self = .gpuFailed
        }
    }
}
