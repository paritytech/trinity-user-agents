import TrUAPIHost

/// The core's numbering of a tree's Materials and `Touch` nodes: each kind depth first, a node before its children,
/// counting the nodes inside Text and Button children that a face does not draw.
public struct MaterialsNumbering {
    /// One entry per `Touch` node. Nil where the core lets the node take no touch.
    public private(set) var touchProps: [TouchProps?] = []
    /// The `Touch` node a Materials node reads, by Materials index: the one around it that takes touch, through any
    /// that takes none. A node with no such `Touch` node around it reads none.
    public private(set) var enclosingTouch: [Int: Int] = [:]
    private var materialsCount = 0

    /// Asks the core once which `Touch` nodes take touch, and only for a tree that has one, because the question copies
    /// the whole tree to the core.
    public init(tree: RendererNode) {
        let holdsTouch = Self.counts(in: [tree]).touch > 0
        self.init(tree: tree, takesTouch: holdsTouch ? rendererTouchNodes(tree: tree) : [])
    }

    init() {}

    init(tree: RendererNode, takesTouch: [Bool]) {
        visit(tree, enclosing: nil, takesTouch: takesTouch)
    }

    /// The Materials and `Touch` nodes in `nodes` and below, without asking the core.
    public static func counts(in nodes: [RendererNode]) -> (materials: Int, touch: Int) {
        var numbering = MaterialsNumbering()
        nodes.forEach { numbering.visit($0, enclosing: nil, takesTouch: []) }
        return (numbering.materialsCount, numbering.touchProps.count)
    }
}

private extension MaterialsNumbering {
    mutating func visit(_ node: RendererNode, enclosing: Int?, takesTouch: [Bool]) {
        switch node {
        case let .materials(_, children):
            if let enclosing {
                enclosingTouch[materialsCount] = enclosing
            }
            materialsCount += 1
            children.forEach { visit($0, enclosing: enclosing, takesTouch: takesTouch) }
        case let .touch(props, children):
            let index = touchProps.count
            let takes = takesTouch.indices.contains(index) && takesTouch[index]
            touchProps.append(takes ? props : nil)
            children.forEach { visit($0, enclosing: takes ? index : enclosing, takesTouch: takesTouch) }
        case let .box(_, _, children),
             let .column(_, _, children),
             let .row(_, _, children),
             let .text(_, _, children),
             let .button(_, _, children):
            children.forEach { visit($0, enclosing: enclosing, takesTouch: takesTouch) }
        case .nil,
             .string,
             .image,
             .spacer,
             .textField:
            break
        }
    }
}

public extension RendererNode {
    /// Whether the tree holds any Materials or `Touch` node, without asking the core.
    var holdsMaterialsOrTouch: Bool {
        let counts = MaterialsNumbering.counts(in: [self])
        return counts.materials > 0 || counts.touch > 0
    }
}
