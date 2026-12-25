import UIKit

extension AppNavigationController {
    /// `root` in a stack whose Top bar is white on dark glass over the camera, whatever the app's theme.
    static func scanner(
        root: UIViewController,
        title: String = String(localized: .tabScan)
    ) -> AppNavigationController {
        root.title = title

        let stack = AppNavigationController(rootViewController: root)
        stack.overrideUserInterfaceStyle = .dark
        return stack
    }
}
