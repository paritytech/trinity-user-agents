import CoreGraphics
import Foundation

/// A timed settle that eases the Docklet's hide progress onto a rest: it gathers speed, then slows into the rest. It
/// introduces auto-hide, so the user can follow the bar to the edge. Time is passed in, so the type reads no clock.
struct DockletGlide {
    /// Length of the glide in seconds.
    static let duration: TimeInterval = 0.9
    /// Control points of the cubic bezier the glide follows, with its ends at (0, 0) and (1, 1). The start eases in
    /// gently and the long tail settles softly.
    static let controlPoints = (first: CGPoint(x: 0.4, y: 0), second: CGPoint(x: 0.12, y: 1))

    let start: TimeInterval
    let rest: DockletRest
    let startProgress: CGFloat

    /// Whether the glide has run its full length by `time`.
    func hasLanded(at time: TimeInterval) -> Bool {
        time - start >= Self.duration
    }

    /// Hide progress at `time`, from `startProgress` at the start to the rest's progress at the landing.
    func progress(at time: TimeInterval) -> CGFloat {
        let share = CGFloat((time - start) / Self.duration).clampedToUnit
        return startProgress + (rest.progress - startProgress) * Self.eased(share)
    }
}

private extension DockletGlide {
    /// The bezier's height at the point whose horizontal position is `share`.
    static func eased(_ share: CGFloat) -> CGFloat {
        let (first, second) = controlPoints
        let parameter = parameter(forX: share, first: first.x, second: second.x)
        return bezier(parameter, first.y, second.y)
    }

    /// The curve parameter whose horizontal position is `horizontal`, found by bisection. The control points lie
    /// within 0...1 horizontally, so the horizontal position rises with the parameter.
    static func parameter(forX horizontal: CGFloat, first: CGFloat, second: CGFloat) -> CGFloat {
        var lower: CGFloat = 0
        var upper: CGFloat = 1
        for _ in 0 ..< 24 {
            let middle = (lower + upper) / 2
            if bezier(middle, first, second) < horizontal {
                lower = middle
            } else {
                upper = middle
            }
        }
        return (lower + upper) / 2
    }

    /// One coordinate of a cubic bezier from 0 to 1 with inner control values `first` and `second`.
    static func bezier(_ parameter: CGFloat, _ first: CGFloat, _ second: CGFloat) -> CGFloat {
        let inverse = 1 - parameter
        return 3 * inverse * inverse * parameter * first
            + 3 * inverse * parameter * parameter * second
            + parameter * parameter * parameter
    }
}
