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
            dropTopBarTransition(in: navigationController)
            applyChrome(incoming)
            return
        }
        // UIKit announces the staying screen again when a back swipe is cancelled. The swipe's own handlers settle it.
        guard !coordinator.isCancelled else {
            return
        }

        applyWidgetLayout(for: incoming, animatingAlongside: coordinator)
        changeTopBar(in: navigationController, showing: target, alongside: coordinator)

        let targetState = chromeController.resolvedState(for: incoming)
        let currentState = chromeController.foldController.state
        if (currentState == .hidden) != (targetState == .hidden) {
            carryDocklet(
                from: currentState,
                to: targetState,
                in: navigationController,
                coordinator: coordinator,
                incoming: incoming
            )
            return
        }
        animateWithTransition(coordinator, changes: { [weak self] in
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

extension MainTabBarViewController {
    /// Runs `changes` so they follow the transition, off the main thread unless the user drives it.
    func animateWithTransition(
        _ coordinator: UIViewControllerTransitionCoordinator,
        initialVelocity: CGFloat = 0,
        changes: @escaping () -> Void,
        completion: ((UIViewControllerTransitionCoordinatorContext) -> Void)? = nil
    ) {
        guard coordinator.isInteractive else {
            // UIKit drives alongside animations from the main thread, so a heavy incoming screen would stall them.
            let spring = SlideLead.timingParameters(initialVelocity: initialVelocity)
            let animator = UIViewPropertyAnimator(duration: coordinator.transitionDuration, timingParameters: spring)
            animator.addAnimations(changes)
            animator.startAnimation()
            if let completion {
                coordinator.animate(alongsideTransition: nil, completion: completion)
            }
            return
        }
        coordinator.animate(alongsideTransition: { _ in changes() }, completion: completion)
    }
}

private extension MainTabBarViewController {
    /// Where the carried Docklet starts and ends along the x axis, and the chrome's visible width at each end when
    /// the screen that hides the Docklet slides in over it. A nil mask leaves the chrome unmasked.
    struct DockletCarry {
        let startOffset: CGFloat
        let endOffset: CGFloat
        let startMaskWidth: CGFloat?
        let endMaskWidth: CGFloat?
    }

    /// The share of the width the system push moves the lower screen left by while the upper screen covers it.
    static let navigationParallax: CGFloat = 0.3

    /// Carries the live Docklet with the screen that shows it, as with `hidesBottomBarWhenPushed`. On the lower
    /// screen it moves at the navigation parallax rate and is masked at the edge of the upper screen; on the upper
    /// screen it slides in or out from the right edge. The chrome commits only once the transition ends: committing
    /// when an interactive pop's finger lifts would slide the Docklet in over the screens.
    func carryDocklet(
        from current: TabBarVisibilityState,
        to target: TabBarVisibilityState,
        in navigationController: AppNavigationController,
        coordinator: UIViewControllerTransitionCoordinator,
        incoming: TabBarChromeContext
    ) {
        let carry = dockletCarry(
            isPush: isPush(in: navigationController, coordinator: coordinator),
            current: current,
            target: target
        )
        let framesPerSecond = view.window?.windowScene?.screen.maximumFramesPerSecond ?? 60
        let lead: SlideLead = coordinator.isInteractive ? .atStart : .oneFrame(framesPerSecond: framesPerSecond)
        UIView.performWithoutAnimation {
            if current == .hidden {
                chromeController.setInteractiveTarget(target)
            }
            applyCarryPose(carry, progress: lead.progress)
        }
        chromeController.beginNavigationCarry()
        animateWithTransition(
            coordinator,
            initialVelocity: lead.velocity,
            changes: { [weak self] in
                self?.applyCarryPose(carry, progress: 1)
            },
            completion: { [weak self] context in
                guard let self else {
                    return
                }
                chromeController.endNavigationCarry()
                guard navigationController === container.selectedController else {
                    refreshChrome()
                    return
                }
                let landing = context.isCancelled ? current : target
                settleCarriedDocklet(landingHidden: landing == .hidden)
                let staying = context.isCancelled
                    ? stayingChromeContext(in: navigationController, context: context)
                    : nil
                applyChrome(staying ?? incoming)
            }
        )
    }

    func applyCarryPose(_ carry: DockletCarry, progress: CGFloat) {
        func interpolate(_ start: CGFloat, _ end: CGFloat) -> CGFloat {
            start + (end - start) * progress
        }
        chromeController.setNavigationOffset(interpolate(carry.startOffset, carry.endOffset))
        guard let startMaskWidth = carry.startMaskWidth, let endMaskWidth = carry.endMaskWidth else {
            return
        }
        chromeController.setNavigationMask(visibleWidth: interpolate(startMaskWidth, endMaskWidth))
    }

    /// A push keeps the outgoing screen in the stack; a pop has already removed it.
    func isPush(
        in navigationController: UINavigationController,
        coordinator: UIViewControllerTransitionCoordinator
    ) -> Bool {
        guard let outgoing = coordinator.viewController(forKey: .from) else {
            return false
        }
        return navigationController.viewControllers.contains(outgoing)
    }

    func dockletCarry(
        isPush: Bool,
        current: TabBarVisibilityState,
        target: TabBarVisibilityState
    ) -> DockletCarry {
        let width = chromeController.view.bounds.width
        let coveredOffset = -Self.navigationParallax * width
        let showsOnLowerScreen = isPush ? current != .hidden : target != .hidden
        switch (isPush, showsOnLowerScreen) {
        case (true, true):
            return DockletCarry(startOffset: 0, endOffset: coveredOffset, startMaskWidth: width, endMaskWidth: 0)
        case (false, true):
            return DockletCarry(startOffset: coveredOffset, endOffset: 0, startMaskWidth: 0, endMaskWidth: width)
        case (true, false):
            return DockletCarry(startOffset: width, endOffset: 0, startMaskWidth: nil, endMaskWidth: nil)
        case (false, false):
            return DockletCarry(startOffset: 0, endOffset: width, startMaskWidth: nil, endMaskWidth: nil)
        }
    }

    func settleCarriedDocklet(landingHidden: Bool) {
        UIView.performWithoutAnimation {
            if landingHidden {
                chromeController.setInteractiveTarget(.hidden)
            } else {
                chromeController.setNavigationOffset(0)
            }
        }
    }
}

private extension MainTabBarViewController {
    /// Where UIKit's slide already is when the Docklet's own animation starts: its progress, and its velocity
    /// relative to the distance left, which is the unit `UISpringTimingParameters` takes.
    struct SlideLead {
        let progress: CGFloat
        let velocity: CGFloat

        /// UIKit's push and pop slide is a critically damped spring with a 0.3 s response.
        static let frequency: CGFloat = 2 * .pi / 0.3

        static let atStart = SlideLead(progress: 0, velocity: 0)

        static func timingParameters(initialVelocity: CGFloat) -> UISpringTimingParameters {
            UISpringTimingParameters(
                mass: 1,
                stiffness: frequency * frequency,
                damping: 2 * frequency,
                initialVelocity: CGVector(dx: initialVelocity, dy: initialVelocity)
            )
        }

        /// The Docklet's animation first renders one frame after UIKit's slide. Starting the spring from UIKit's
        /// state one frame in replays the rest of its curve exactly, since a spring's future depends only on its
        /// position and velocity.
        static func oneFrame(framesPerSecond: Int) -> SlideLead {
            let phase = frequency / CGFloat(framesPerSecond)
            let remaining = (1 + phase) * exp(-phase)
            return SlideLead(
                progress: 1 - remaining,
                velocity: frequency * phase / (1 + phase)
            )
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
        // An item set as the view loads would otherwise change the bar at once, ahead of the transition.
        viewController.loadViewIfNeeded()
        observeTopBarItem(of: viewController)
        track(of: navigationController, showing: viewController, animated: animated)
        guard navigationController === container.selectedController else {
            return
        }
        topBar.bindScrollEdge(toContentOf: viewController)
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
        guard navigationController === container.selectedController else {
            return
        }
        topBar.bindScrollEdge(toContentOf: viewController)
    }
}
