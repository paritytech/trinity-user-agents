import UIKit
import UIKitExt

// MARK: - Navigation transitions

extension MainTabBarViewController: TopmostChildProviding {
    var topmostChild: UIViewController? {
        container.selectedController
    }
}

extension MainTabBarViewController {
    func chromeContext(
        tabController: UIViewController,
        stack: [UIViewController],
        showing target: UIViewController
    ) -> TabBarChromeContext {
        TabBarChromeContext(
            tabController: tabController,
            contentController: target,
            foldDerived: TabBarHiddenPolicy.deriveFoldState(in: stack, showing: target, isAlwaysShown: isAlwaysShown),
            screen: target
        )
    }
}

private extension MainTabBarViewController {
    func stayingChromeContext(
        in navigationController: UINavigationController,
        context: UIViewControllerTransitionCoordinatorContext
    ) -> TabBarChromeContext? {
        guard let staying = context.viewController(forKey: .from) else {
            return nil
        }
        let restored = TabBarHiddenPolicy.stackAfterCancelledPop(
            stack: navigationController.viewControllers,
            staying: staying
        )
        return chromeContext(tabController: navigationController, stack: restored, showing: staying)
    }

    func track(
        of navigationController: AppNavigationController,
        showing target: UIViewController,
        animated: Bool
    ) {
        let incoming = chromeContext(
            tabController: navigationController,
            stack: navigationController.viewControllers,
            showing: target
        )

        guard animated, let coordinator = navigationController.transitionCoordinator else {
            applyChrome(incoming)
            return
        }

        applyWidgetLayout(for: incoming, animatingAlongside: coordinator)
        if !coordinator.isInteractive {
            crossfadeStatusBarTitle(showing: target, duration: coordinator.transitionDuration)
        }

        let targetState = chromeController.resolvedState(for: incoming)
        coordinator.animate(alongsideTransition: { [weak self] _ in
            self?.chromeController.setInteractiveTarget(targetState)
        })

        coordinator.notifyWhenInteractionChanges { [weak self] context in
            guard let self else {
                return
            }
            let staying = context.isCancelled
                ? stayingChromeContext(in: navigationController, context: context)
                : nil
            applyChrome(staying ?? incoming)
        }
    }
}

// MARK: - AppNavigationControllerTransitionObserving

extension MainTabBarViewController: AppNavigationControllerTransitionObserving {
    func appNavigationController(
        _ navigationController: AppNavigationController,
        willShow viewController: UIViewController,
        animated: Bool
    ) {
        track(of: navigationController, showing: viewController, animated: animated)
        // A screen that switches the bar at once is back under the status strip from the start
        // of the pop, so the strip draws its blur for the whole transition.
        if
            navigationController === container.selectedController,
            (viewController as? NavigationBarHiding)?.switchesNavigationBarAtOnce == true {
            bindScrollEdgeInteraction()
        }
    }

    func appNavigationController(
        _ navigationController: AppNavigationController,
        didShow viewController: UIViewController,
        animated _: Bool
    ) {
        applyChrome(chromeContext(
            tabController: navigationController,
            stack: navigationController.viewControllers,
            showing: viewController
        ))
        if navigationController === container.selectedController {
            bindScrollEdgeInteraction()
        }
    }
}
