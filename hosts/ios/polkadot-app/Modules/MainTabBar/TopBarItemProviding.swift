import PolkadotUI
import UIKit

@MainActor
protocol TopBarItemProviding: AnyObject {
    var topBarItem: TopBarItem { get }
    var onTopBarItemChanged: (() -> Void)? { get set }
}

extension UIViewController {
    /// What the Top bar shows for this screen: its own item, or its title and the way back.
    var resolvedTopBarItem: TopBarItem {
        if let provider = self as? TopBarItemProviding {
            return provider.topBarItem
        }
        // Screens set their title in `viewDidLoad`, and the bar asks for it before a push loads the view.
        loadViewIfNeeded()
        return TopBarItem(title: navigationItem.title ?? "", back: topBarBack)
    }

    /// Pops the screen. Nil for the first screen of a stack.
    var topBarBack: TopBarItem.Back? {
        guard navigationController?.viewControllers.first !== self else {
            return nil
        }
        return TopBarItem.Back(accessibilityLabel: String(localized: .Common.back)) { [weak self] in
            self?.popFromTopBar()
        }
    }
}

private extension UIViewController {
    func popFromTopBar() {
        guard
            let navigationController,
            navigationController.transitionCoordinator == nil,
            navigationController.topViewController === self
        else {
            return
        }
        navigationController.popViewController(animated: true)
    }
}
