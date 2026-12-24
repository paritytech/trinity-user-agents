import UIKit

/// Takes a touch wherever the accessory does, because a control's touch area reaches past its bounds.
final class TopBarAccessorySlot: UIView {
    override func point(inside point: CGPoint, with event: UIEvent?) -> Bool {
        subviews.contains { $0.point(inside: convert(point, to: $0), with: event) }
    }
}
