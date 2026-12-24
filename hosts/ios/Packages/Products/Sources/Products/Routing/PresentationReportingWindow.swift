import UIKit

/// Reports each subview it is about to lose. A closed screen's container
/// leaves the window, also when a whole stack is dismissed at once, so this is
/// when a ``ProductPresentationQueue`` looks again.
open class PresentationReportingWindow: UIWindow {
    public var onSubviewRemoved: (@MainActor () -> Void)?

    override open func willRemoveSubview(_ subview: UIView) {
        super.willRemoveSubview(subview)
        onSubviewRemoved?()
    }
}
