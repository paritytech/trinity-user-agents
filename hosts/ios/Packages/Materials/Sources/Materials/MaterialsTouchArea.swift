import CoreGraphics
import Foundation
import Observation
import TrUAPIHost

/// One `Touch` node of a face at one size: the core's trail, fired triggers and replay clock for it. `revision` moves
/// on every finger sample, so a Material that reads no time still draws the new touch.
@MainActor
@Observable
public final class MaterialsTouchArea {
    let native: any NativeTouchAreaProtocol
    let props: TouchProps
    let size: CGSize
    public private(set) var revision = 0
    private var activatedDrags: Set<Int> = []

    init(native: any NativeTouchAreaProtocol, props: TouchProps, size: CGSize) {
        self.native = native
        self.props = props
        self.size = size
    }

    /// The actions VoiceOver offers, one per trigger: every tap, and each drag until VoiceOver played it, since the
    /// core fires a drag once. A trail has no single action to stand in for.
    public var accessibilityActions: [MaterialsTouchAction] {
        props.triggers.enumerated().compactMap { index, trigger -> MaterialsTouchAction? in
            let action = MaterialsTouchAction(trigger: index, name: trigger.action)
            return switch trigger.when {
            case .tap: action
            case .drag: activatedDrags.contains(index) ? nil : action
            case .trailCovers: nil
            }
        }
    }

    /// Takes one finger sample in points from the node's top left, `time` on the `CACurrentMediaTime` clock, and
    /// returns the actions it fires.
    public func sample(_ phase: TouchPhase, at point: CGPoint, time: TimeInterval) -> [String] {
        let actions = native.touch(phase: phase, x: point.x, y: point.y, atSeconds: time)
        revision += 1
        return actions
    }

    /// Plays the finger path that meets the trigger at `index` through the core, so a VoiceOver activation fires
    /// only what a finger would.
    public func activate(trigger index: Int, time: TimeInterval) -> [String] {
        guard props.triggers.indices.contains(index) else { return [] }
        switch props.triggers[index].when {
        case let .tap(region):
            let centre = centre(of: region)
            return sample(.down, at: centre, time: time) + sample(.up, at: centre, time: time)
        case let .drag(from, to):
            let end = centre(of: to)
            let actions = sample(.down, at: centre(of: from), time: time)
                + sample(.move, at: end, time: time)
                + sample(.up, at: end, time: time)
            if !activatedDrags.contains(index) { activatedDrags.insert(index) }
            return actions
        case .trailCovers:
            return []
        }
    }

    private func centre(of region: Region) -> CGPoint {
        let perMille = 1_000.0
        return CGPoint(
            x: (Double(region.x) + Double(region.width) / 2) / perMille * size.width,
            y: (Double(region.y) + Double(region.height) / 2) / perMille * size.height
        )
    }
}

/// An action VoiceOver offers for a `Touch` node, by the trigger it plays, so triggers that share an action name stay
/// apart.
public struct MaterialsTouchAction: Equatable, Sendable {
    /// The trigger's place in the node's props.
    public let trigger: Int
    public let name: String
}
