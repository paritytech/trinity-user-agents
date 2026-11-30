import TrUAPIHost

/// How far the app got compiling one Materials node's layers.
enum MaterialsCompileState: Equatable {
    case notStarted
    case ready
    /// `layer` is the index, in drawing order, of the first layer that did not compile.
    case failed(layer: Int)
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
    /// draw layers; every other render context draws the node Plain.
    init(node: NodeMaterials?, context: RenderContext, compile: MaterialsCompileState) {
        guard context.drawsMaterials, case let .ready(layers)? = node, !layers.isEmpty else {
            self.init(draw: .plain, report: nil)
            return
        }

        switch compile {
        case .notStarted:
            self.init(draw: .plain, report: nil)
        case .ready:
            self.init(draw: .layers(layers), report: nil)
        case let .failed(layer):
            let material = layers.indices.contains(layer) ? layers[layer].material : nil
            self.init(draw: .plain, report: Report(material: material, reason: .unsupported))
        }
    }

    private init(draw: Draw, report: Report?) {
        self.draw = draw
        self.report = report
    }
}

extension RenderContext {
    var drawsMaterials: Bool {
        if case .pocketCard = self { return true }
        return false
    }
}
