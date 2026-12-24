import UIKit

/// A `Touch` node of a card, as the core decided it.
public struct WidgetTouchNode: Equatable, Sendable {
    public enum Drag: Equatable, Sendable {
        /// A drag mostly sideways. A drag mostly up or down scrolls the chat.
        case horizontal
        /// Every drag that starts inside the node.
        case any
    }

    /// The node's place among the tree's `Touch` nodes, depth first.
    public let index: UInt32
    public let drag: Drag
    /// False for a node past a limit, which draws its children like a box.
    public let takesTouch: Bool

    public init(index: UInt32, drag: Drag, takesTouch: Bool) {
        self.index = index
        self.drag = drag
        self.takesTouch = takesTouch
    }
}

/// Whether a finger that moved inside a `Touch` node is the node's, or the chat's to scroll.
public enum WidgetDragDecision: Equatable, Sendable {
    case undecided
    case begin
    case fail
}

public extension WidgetTouchNode.Drag {
    /// How far a finger moves before a `horizontal` node decides, in points.
    static let slop: CGFloat = 10

    /// An `any` node keeps every finger from its first contact. A `horizontal` node keeps one that moved `slop` mostly
    /// sideways, and leaves one that moved mostly up or down to the chat.
    func decision(movedBy moved: CGVector) -> WidgetDragDecision {
        switch self {
        case .any:
            return .begin
        case .horizontal:
            guard hypot(moved.dx, moved.dy) >= Self.slop else { return .undecided }
            return abs(moved.dx) > abs(moved.dy) ? .begin : .fail
        }
    }
}

public enum WidgetTouchPhase: Sendable {
    case down
    case move
    case up
    case cancel
}

/// An action VoiceOver offers for a `Touch` node, one per trigger, so triggers that share an action name stay apart.
public struct WidgetTouchAction: Identifiable, Equatable, Sendable {
    /// The trigger's place in the node's props.
    public let id: Int
    public let name: String

    public init(id: Int, name: String) {
        self.id = id
        self.name = name
    }
}

/// The core's state of one `Touch` node: the trail, the fired triggers, the last touch and the replay clock.
@MainActor
public protocol WidgetTouchTracking: AnyObject {
    /// The actions VoiceOver offers for the node now.
    var accessibilityActions: [WidgetTouchAction] { get }

    /// Takes one finger sample in points from the node's top left, and returns the actions it fires.
    func touch(_ phase: WidgetTouchPhase, at point: CGPoint, time: TimeInterval) -> [String]

    /// Plays `action` as a finger meeting its trigger would, and returns the actions that fired.
    func activate(_ action: WidgetTouchAction, time: TimeInterval) -> [String]
}

/// Hands each `Touch` node of a card its state, by the node's index and its size in points. The same node at the same
/// size gets the same state back, so its trail and fired triggers stay while the card redraws. Nil draws the node's
/// children alone. `area` only looks the state up and has no side effects, so a view body may call it. `makeArea` makes
/// the state, and is called outside view updates.
public struct WidgetTouchAreas: Sendable {
    public typealias AreaForNode = @MainActor @Sendable (_ index: UInt32, _ size: CGSize) -> (any WidgetTouchTracking)?

    private let lookUp: AreaForNode
    private let make: AreaForNode

    public init(lookUp: @escaping AreaForNode, make: @escaping AreaForNode) {
        self.lookUp = lookUp
        self.make = make
    }

    @MainActor
    public func area(_ index: UInt32, size: CGSize) -> (any WidgetTouchTracking)? {
        lookUp(index, size)
    }

    @MainActor
    public func makeArea(_ index: UInt32, size: CGSize) -> (any WidgetTouchTracking)? {
        make(index, size)
    }
}
