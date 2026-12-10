import TrUAPIHost

/// How far the app got loading one Materials node's image arguments and compiling its layers.
enum MaterialsCompileState: Equatable {
    /// Its image arguments are still loading, or its layers compiling.
    case notStarted
    case ready
    /// `layer` is the index, in drawing order, of the first layer that did not compile.
    case failed(layer: Int)
    /// An image argument of `layer` could not be fetched, `notFound`, or failed the core's image check.
    case imageFailed(layer: Int, reason: MaterialFailure)
    /// Its layers drew, but stayed over the GPU budget at the cheapest step.
    case overBudget
    /// The GPU could not prepare the node for a reason no material caused.
    case gpuFailed
}

/// What one Materials node draws, and what the app reports to the core about it.
struct MaterialsNodeModel: Equatable {
    enum Draw: Equatable {
        case plain
        case layers([ReadyLayer])
    }

    struct Report: Equatable {
        let material: Bytes32?
        let reason: MaterialFailure
    }

    let draw: Draw
    let report: Report?

    /// `node` is the core's state for this node, nil while the core has not named it. Only Pocket card faces
    /// draw layers; every other render context draws the node Plain. Layers wait for every image among the node's
    /// children, `childrenSettled`, so they never draw over blank art.
    init(node: NodeMaterials?, context: RenderContext, compile: MaterialsCompileState, childrenSettled: Bool) {
        guard context.drawsMaterials, case let .ready(layers)? = node, !layers.isEmpty else {
            self.init(draw: .plain, report: nil)
            return
        }

        switch compile {
        case .notStarted,
             .gpuFailed:
            self.init(draw: .plain, report: nil)
        case .ready:
            self.init(draw: childrenSettled ? .layers(layers) : .plain, report: nil)
        case let .failed(layer):
            self.init(draw: .plain, report: Report(layers: layers, failedLayer: layer, reason: .unsupported))
        case let .imageFailed(layer, reason):
            self.init(draw: .plain, report: Report(layers: layers, failedLayer: layer, reason: reason))
        case .overBudget:
            self.init(draw: .plain, report: Report(material: nil, reason: .limitExceeded))
        }
    }

    private init(draw: Draw, report: Report?) {
        self.draw = draw
        self.report = report
    }
}

private extension MaterialsNodeModel.Report {
    init(layers: [ReadyLayer], failedLayer: Int, reason: MaterialFailure) {
        self.init(material: layers.indices.contains(failedLayer) ? layers[failedLayer].material : nil, reason: reason)
    }
}

extension RenderContext {
    var drawsMaterials: Bool {
        if case .pocketCard = self { return true }
        return false
    }
}
