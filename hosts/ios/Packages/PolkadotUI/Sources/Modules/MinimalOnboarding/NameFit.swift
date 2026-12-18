import UIKit

/// How big the name is drawn. On a screen too short for the name at full size between the question and the keys, the
/// name and its number shrink until they fit; the question always stays.
enum NameFit {
    /// The dice beside the number, whose row never gets shorter than it.
    static let diceSide: CGFloat = 44

    /// The name's two lines and the number's row under them.
    static func height(size: CGFloat) -> CGFloat {
        2 * size * UsernameTextView.lineHeight + max(diceSide, ceil(UsernameTextView.font(size: size).lineHeight))
    }

    /// The largest size, in half points, whose name and number fit `height`: never above full size, and never below
    /// the smallest a long name shrinks to.
    static func size(fitting height: CGFloat) -> CGFloat {
        let full = UsernameTextView.fullSize
        guard height < self.height(size: full) else { return full }
        let lines = 2 * UsernameTextView.lineHeight
        let numberLine = UsernameTextView.font(size: full).lineHeight / full
        let evenly = height / (lines + numberLine)
        let estimate = evenly * numberLine >= diceSide ? evenly : (height - diceSide) / lines
        // the number's row is a whole number of points, so the estimate can be half a point too large
        var size = max(UsernameTextView.minimumSize, (estimate * 2).rounded(.down) / 2)
        while size > UsernameTextView.minimumSize, self.height(size: size) > height {
            size -= 0.5
        }
        return size
    }
}
