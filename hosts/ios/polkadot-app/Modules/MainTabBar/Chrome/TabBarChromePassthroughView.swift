import UIKit

/// The chrome's full-bleed root: transparent to touches except, while a panel is open, the area outside it that
/// dismisses on tap, and the Grab zone while a tip is up.
final class TabBarChromePassthroughView: UIView {
    var isOutsideTapEnabled = false
    /// The Grab zone while a tip is up, else `.zero`. A tip's popover passes on only the touches the chrome claims,
    /// so claiming the zone lets a drag from it through.
    var tipGrabZone: CGRect = .zero

    override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
        let hitView = super.hitTest(point, with: event)

        guard hitView === self else {
            return hitView
        }
        return isOutsideTapEnabled || tipGrabZone.contains(point) ? self : nil
    }
}
