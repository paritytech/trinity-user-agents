import DesignSystem
import PolkadotUI
import SnapKit
import UIKit

extension AppNavigationController {
    enum Bar {
        /// A Top bar of the stack's own, without the Status button.
        case stackTopBar
        /// The Top bar that the tab container shares between its stacks.
        case containerTopBar
        /// The system navigation bar, for debug screens.
        case system
    }

    /// Close, for the first screen of a presented stack. Nil in a stack that is not presented.
    var topBarClose: TopBarItem.Back? {
        guard presentingViewController != nil else { return nil }

        return TopBarItem.Back(
            style: .close,
            accessibilityLabel: String(localized: .Common.close)
        ) { [weak self] in
            self?.presentingViewController?.dismiss(animated: true)
        }
    }

    /// Whether the stack is a sheet, whose top edge is not under the system status bar. Known once it is presented.
    var isPageSheet: Bool {
        let sheetStyles: [UIModalPresentationStyle] = [.automatic, .pageSheet, .formSheet]
        return presentingViewController != nil && sheetStyles.contains(modalPresentationStyle)
    }

    /// Each screen carries its own inset, so both screens of a transition keep theirs.
    func applyTopBarSafeArea(to screen: UIViewController) {
        screen.additionalSafeAreaInsets.top =
            switch bar {
            case .stackTopBar: stackTopBarOffset + TopBarView.safeAreaHeight
            case .containerTopBar: TopBarView.safeAreaHeight
            case .system: 0
            }
    }

    /// Call as the stack appears, before its first layout. Only then is it known how the stack is presented, and so
    /// where the bar sits.
    func prepareStackTopBar() {
        guard bar == .stackTopBar else { return }

        viewControllers.forEach(applyTopBarSafeArea)
        if presentingViewController == nil, let firstScreen = viewControllers.first,
           firstScreen.resolvedTopBarItem.isEmpty {
            firstScreen.additionalSafeAreaInsets.top = 0
        }

        guard stackTopBar == nil else { return }
        stackTopBar = StackTopBar(stack: self)
    }
}

private extension AppNavigationController {
    /// The space between the top safe area and the bar.
    var stackTopBarOffset: CGFloat {
        isPageSheet ? DSSpacings.smallIncreased : 0
    }
}

/// The Top bar of a stack outside the tab container. It follows the pushes, pops and back swipes of the stack.
@MainActor
final class StackTopBar {
    private weak var stack: AppNavigationController?
    private let topBar: TopBarView
    /// The transition the bar follows. Nil while none runs.
    private var transitionID: UUID?

    init(stack: AppNavigationController) {
        self.stack = stack
        topBar = TopBarView(logo: UIImage(resource: .polkadotLogoLoading), tintsStatusBar: !stack.isPageSheet)
        install(in: stack)

        guard let screen = stack.topViewController else { return }
        observeItem(of: screen)
        show(screen)
    }

    /// Changes the bar to `screen`'s item with the transition that brings `screen` in, or at once without one.
    func follow(_ screen: UIViewController, animated: Bool) {
        // UIKit may have added views of its own since the last transition.
        stack?.view.bringSubviewToFront(topBar)
        observeItem(of: screen)

        // The bar ignores new content while a crossfade that this change overtakes still runs.
        transitionID = nil
        topBar.endCrossfade(isCancelled: true)

        // While the stack itself is presented, its coordinator is that of the presentation.
        guard
            animated,
            let coordinator = stack?.transitionCoordinator,
            coordinator.viewController(forKey: .to) === screen
        else {
            show(screen)
            return
        }
        change(to: screen, alongside: coordinator)
    }

    func show(_ screen: UIViewController) {
        let item = screen.resolvedTopBarItem
        topBar.bind(item)
        showBar(for: item)
        bindScrollEdge(to: screen, showing: item)
    }
}

private extension StackTopBar {
    func install(in stack: AppNavigationController) {
        guard let stackView = stack.view else { return }

        stackView.addSubview(topBar)
        topBar.snp.makeConstraints { make in
            make.leading.trailing.top.equalToSuperview()
            make.bottom.equalTo(stackView.safeAreaLayoutGuide.snp.top)
                .offset(stack.stackTopBarOffset + TopBarView.safeAreaHeight)
        }
    }

    func observeItem(of screen: UIViewController) {
        // A title set as the view loads would otherwise change the bar at once, ahead of the transition.
        screen.loadViewIfNeeded()
        (screen as? TopBarItemProviding)?.onTopBarItemChanged = { [weak self] in
            // The end of a transition binds the item again, so a change does not animate over the running one.
            guard let self, transitionID == nil, let topScreen = stack?.topViewController else { return }
            show(topScreen)
        }
    }

    func change(to screen: UIViewController, alongside coordinator: UIViewControllerTransitionCoordinator) {
        let transitionID = UUID()
        self.transitionID = transitionID

        let item = screen.resolvedTopBarItem
        bindScrollEdge(to: screen, showing: item)
        if coordinator.isInteractive {
            topBar.beginCrossfade(to: item)
        } else {
            topBar.bind(item, fadeDuration: coordinator.transitionDuration)
        }

        coordinator.animate(alongsideTransition: { [weak self] _ in
            self?.showBar(for: item)
            self?.topBar.showCrossfadeTarget()
        }, completion: { [weak self] context in
            guard let self, self.transitionID == transitionID else { return }

            self.transitionID = nil
            topBar.endCrossfade(isCancelled: context.isCancelled)
            let shownScreen = context.isCancelled ? context.viewController(forKey: .from) : screen
            show(shownScreen ?? screen)
        })
    }

    func showBar(for item: TopBarItem) {
        topBar.alpha = item.isEmpty ? 0 : 1
    }

    func bindScrollEdge(to screen: UIViewController, showing item: TopBarItem) {
        topBar.bindScrollEdge(toContentOf: item.isEmpty ? nil : screen)
    }
}

private extension TopBarItem {
    /// A first screen with no name and no way out has no bar, as at the start of onboarding.
    var isEmpty: Bool {
        title.isEmpty && back == nil && buttons.isEmpty
    }
}
