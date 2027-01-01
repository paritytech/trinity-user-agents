import UIKit

/// Allows the back swipe that starts anywhere on the content while the navigation bar is hidden. UIKit's own delegate
/// refuses it then, so this one stands in for it until the bar shows again.
@available(iOS 26, *)
public final class HiddenBarBackSwipeDelegate: NSObject {
    private weak var navigationController: UINavigationController?
    private weak var systemDelegate: UIGestureRecognizerDelegate?

    public init(navigationController: UINavigationController) {
        self.navigationController = navigationController
        systemDelegate = navigationController.interactiveContentPopGestureRecognizer?.delegate
    }

    /// Call once a transition has ended. A change during a swipe would take the gesture away from the finger.
    public func followNavigationBar() {
        guard let navigationController else {
            return
        }
        navigationController.interactiveContentPopGestureRecognizer?.delegate =
            navigationController.isNavigationBarHidden ? self : systemDelegate
    }
}

@available(iOS 26, *)
extension HiddenBarBackSwipeDelegate: UIGestureRecognizerDelegate {
    public func gestureRecognizerShouldBegin(_: UIGestureRecognizer) -> Bool {
        guard let navigationController else {
            return false
        }
        return navigationController.viewControllers.count > 1 && navigationController.transitionCoordinator == nil
    }
}
