import PolkadotUI
import SnapKit
import UIKit

// MARK: - Installation

extension MainTabBarViewController {
    func installTopBar() {
        view.addSubview(topBarBacking)
        topBarBacking.snp.makeConstraints { make in
            make.leading.trailing.top.equalToSuperview()
            make.bottom.equalTo(view.safeAreaLayoutGuide.snp.top).offset(TopBarView.safeAreaHeight)
        }

        topBarBacking.addSubview(topBar)
        topBar.snp.makeConstraints { make in
            make.leading.trailing.top.equalTo(view.safeAreaLayoutGuide)
        }

        chainStatusHost.install(in: topBar, of: self)
    }
}

// MARK: - Content

extension MainTabBarViewController {
    /// `screen` is the screen being shown. Nil reads the top of the selected Wallet stack.
    func refreshTopBar(showing screen: UIViewController? = nil) {
        crossfadeTopBar(showing: screen, duration: TopBarView.titleFadeDuration)
    }
}

private extension MainTabBarViewController {
    /// Crossfades the title to `screen`'s over `duration`, so it changes with the transition rather than after it.
    /// While the bar is hidden or fades as a whole, the title changes at once.
    func crossfadeTopBar(showing screen: UIViewController?, duration: TimeInterval) {
        topBar.bind(makeTopBarItem(showing: screen), fadeDuration: isTopBarShown ? duration : 0)
    }

    func makeTopBarItem(showing screen: UIViewController?) -> TopBarItem {
        switch container.selection {
        case .spa:
            return (container.selectedController as? TopBarItemProviding)?.topBarItem ?? TopBarItem(title: "")
        case let .tab(index):
            guard tabs.indices.contains(index) else {
                return TopBarItem(title: "")
            }
            let item = tabs[index]
            if item == .wallet, let navigation = container.selectedController as? UINavigationController {
                return makeWalletTopBarItem(navigation: navigation, showing: screen)
            }
            return TopBarItem(title: Self.topBarTitle(for: item))
        }
    }

    func makeWalletTopBarItem(
        navigation: UINavigationController,
        showing screen: UIViewController?
    ) -> TopBarItem {
        let shown = screen ?? navigation.topViewController
        guard let pocketItem = shown as? PocketItemScreen ?? navigation.nearestPocketItem else {
            return TopBarItem(title: Self.topBarTitle(for: .wallet))
        }
        let back = TopBarItem.Back(
            accessibilityLabel: String(localized: .walletMainBackToPocket)
        ) { [weak navigation] in
            guard let navigation, navigation.transitionCoordinator == nil else {
                return
            }
            navigation.popViewController(animated: true)
        }
        return TopBarItem(title: pocketItem.topBarTitle, back: back)
    }

    static func topBarTitle(for item: TabBarItem) -> String {
        switch item {
        case .chat: String(localized: .chatMainTitle)
        case .wallet,
             .browse,
             .settings: String(localized: item.title)
        }
    }
}

// MARK: - Visibility

extension MainTabBarViewController {
    /// Shows or hides the bar for the screen in `context`, with its content. A transition that fades the bar settles
    /// it when it ends, so until then only the content changes.
    func applyTopBar(for context: TabBarChromeContext) {
        guard context.tabController === container.selectedController else {
            return
        }
        refreshTopBar(showing: context.screen)

        guard topBarTransitionID == nil else {
            return
        }
        settleTopBar(showing: context.screen)
    }

    /// Fades the bar in or out with a push or a pop, under the finger when the user drives it. The
    /// title changes over a timed transition, and after one that the user drives.
    func fadeTopBar(
        in navigationController: UINavigationController,
        showing target: UIViewController,
        alongside coordinator: UIViewControllerTransitionCoordinator
    ) {
        guard navigationController === container.selectedController else {
            return
        }

        if !coordinator.isInteractive {
            crossfadeTopBar(showing: target, duration: coordinator.transitionDuration)
        }

        let transitionID = UUID()
        topBarTransitionID = transitionID

        let showsBar = showsTopBar(on: target)
        if showsBar {
            topBarBacking.isHidden = false
        } else {
            isTopBarShown = false
        }

        animateWithTransition(
            coordinator,
            changes: { [weak self] in
                self?.topBarBacking.alpha = showsBar ? 1 : 0
            },
            completion: { [weak self] context in
                guard let self, topBarTransitionID == transitionID else {
                    return
                }
                topBarTransitionID = nil
                let landedScreen = context.isCancelled ? context.viewController(forKey: .from) : target
                settleTopBar(showing: landedScreen)
                if context.isCancelled {
                    bindTopBarScrollEdge(to: landedScreen)
                }
            }
        )
    }

    /// Drops a fade that an unanimated change of its stack overtakes, so its end does not settle the bar for a screen
    /// that is gone.
    func endTopBarFade(in navigationController: UINavigationController) {
        guard navigationController === container.selectedController else {
            return
        }
        topBarTransitionID = nil
    }

    /// Follows a new Tab or product, and drops a fade that belongs to the one it replaces.
    func followMountedController() {
        topBarTransitionID = nil
        bindTopBarScrollEdge(to: container.selectedController)
    }

    /// Draws the scroll edge effect under the bar for `controller`'s content, and none where the bar is hidden.
    func bindTopBarScrollEdge(to controller: UIViewController?) {
        let screen = (controller as? UINavigationController)?.topViewController ?? controller
        topBarBacking.bindScrollEdge(toContentOf: showsTopBar(on: screen) ? screen : nil)
    }
}

private extension MainTabBarViewController {
    /// A Mounted product always has the bar. A native screen has it unless it shows the system navigation bar.
    func showsTopBar(on screen: UIViewController?) -> Bool {
        container.selection.isSPA || screen?.showsSystemNavigationBar != true
    }

    /// Hidden rather than only clear, so VoiceOver skips it.
    func settleTopBar(showing screen: UIViewController?) {
        let showsBar = showsTopBar(on: screen)
        topBarBacking.isHidden = !showsBar
        topBarBacking.alpha = showsBar ? 1 : 0
        isTopBarShown = showsBar
    }
}

// MARK: - Navigation Stack

private extension UINavigationController {
    /// The topmost Pocket item on the stack, at the top or below a deeper screen.
    var nearestPocketItem: PocketItemScreen? {
        viewControllers.reversed().lazy.compactMap { $0 as? PocketItemScreen }.first
    }
}
