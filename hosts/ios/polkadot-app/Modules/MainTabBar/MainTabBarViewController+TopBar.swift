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

        topBarBacking.onStatusBarStyleChange = { [weak self] in
            self?.setNeedsStatusBarAppearanceUpdate()
        }

        topBarBacking.addSubview(topBar)
        topBar.snp.makeConstraints { make in
            make.leading.trailing.top.equalTo(view.safeAreaLayoutGuide)
        }

        topBar.accessoryView = statusButton
        statusButton.addAction(UIAction { [weak self] _ in
            self?.presenter.didRequestNetworks()
        }, for: .touchUpInside)
    }
}

// MARK: - Content

extension MainTabBarViewController {
    /// `screen` is the screen being shown. Nil reads the top of the selected stack.
    func refreshTopBar(showing screen: UIViewController? = nil) {
        changeTopBarContent(showing: screen, duration: TopBarView.titleFadeDuration)
    }

    /// Follows the changes `screen` makes to its item while it is open.
    func observeTopBarItem(of screen: UIViewController) {
        (screen as? TopBarItemProviding)?.onTopBarItemChanged = { [weak self] in
            // The end of a transition binds the item again, so a change does not animate over the running one.
            guard let self, topBarTransitionID == nil else {
                return
            }
            refreshTopBar()
        }
    }
}

private extension MainTabBarViewController {
    /// Changes the content to `screen`'s over `duration`, so it changes with the transition rather than after it.
    /// While the bar is hidden or fades as a whole, the content changes at once. A screen without the bar leaves the
    /// content as it is, so the bar fades out whole.
    func changeTopBarContent(showing screen: UIViewController?, duration: TimeInterval) {
        let screen = screen ?? selectedScreen
        guard showsTopBar(on: screen) else {
            return
        }
        topBar.bind(makeTopBarItem(showing: screen), fadeDuration: isTopBarShown ? duration : 0)
    }

    var selectedScreen: UIViewController? {
        (container.selectedController as? UINavigationController)?.topViewController ?? container.selectedController
    }

    func makeTopBarItem(showing screen: UIViewController?) -> TopBarItem {
        switch container.selection {
        case .spa:
            return (container.selectedController as? TopBarItemProviding)?.topBarItem ?? TopBarItem(title: "")
        case let .tab(index):
            guard tabs.indices.contains(index) else {
                return TopBarItem(title: "")
            }
            // The root of a stack goes by the Tab's name, even when it is a product, as in Browse.
            if let provider = screen as? TopBarItemProviding,
               screen?.navigationController?.viewControllers.first !== screen {
                return provider.topBarItem
            }
            if let pocketItem = screen as? PocketItemScreen {
                return makeTopBarItem(for: pocketItem)
            }
            return TopBarItem(title: Self.topBarTitle(for: tabs[index]))
        }
    }

    func makeTopBarItem(for pocketItem: PocketItemScreen) -> TopBarItem {
        let back = TopBarItem.Back(
            accessibilityLabel: String(localized: .walletMainBackToPocket)
        ) { [weak pocketItem] in
            guard let navigation = pocketItem?.navigationController, navigation.transitionCoordinator == nil else {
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

    /// Fades the bar in or out with a push or a pop, or only its content when both screens have the bar. Both follow
    /// the finger when the user drives the transition.
    func fadeTopBar(
        in navigationController: UINavigationController,
        showing target: UIViewController,
        alongside coordinator: UIViewControllerTransitionCoordinator
    ) {
        guard navigationController === container.selectedController else {
            return
        }

        // The bar ignores new content while a crossfade that this transition overtakes still runs.
        dropTopBarTransition()
        let transitionID = UUID()
        topBarTransitionID = transitionID

        let showsBar = showsTopBar(on: target)
        changeTopBarContent(showing: target, alongside: coordinator)
        if showsBar {
            topBarBacking.isHidden = false
        } else {
            isTopBarShown = false
        }

        animateWithTransition(
            coordinator,
            changes: { [weak self] in
                self?.topBarBacking.alpha = showsBar ? 1 : 0
                self?.topBar.showCrossfadeTarget()
            },
            completion: { [weak self] context in
                guard let self, topBarTransitionID == transitionID else {
                    return
                }
                topBarTransitionID = nil
                topBar.endCrossfade(isCancelled: context.isCancelled)
                let landedScreen = context.isCancelled ? context.viewController(forKey: .from) : target
                refreshTopBar(showing: landedScreen)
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
        dropTopBarTransition()
    }

    /// Follows a new Tab or product, and drops a fade that belongs to the one it replaces.
    func followMountedController() {
        dropTopBarTransition()
        bindTopBarScrollEdge(to: container.selectedController)
    }

    /// Draws the scroll edge effect under the bar for `controller`'s content, and none where the bar is hidden.
    func bindTopBarScrollEdge(to controller: UIViewController?) {
        let screen = (controller as? UINavigationController)?.topViewController ?? controller
        topBarBacking.bindScrollEdge(toContentOf: showsTopBar(on: screen) ? screen : nil)
    }
}

private extension MainTabBarViewController {
    /// Gives the bar `target`'s content over a timed transition, or lays it out for the finger to fade in.
    func changeTopBarContent(
        showing target: UIViewController,
        alongside coordinator: UIViewControllerTransitionCoordinator
    ) {
        guard coordinator.isInteractive, isTopBarShown else {
            changeTopBarContent(showing: target, duration: coordinator.transitionDuration)
            return
        }
        // A Pocket item keeps its title until the finger lets go.
        guard showsTopBar(on: target), !(coordinator.viewController(forKey: .from) is PocketItemScreen) else {
            return
        }
        topBar.beginCrossfade(to: makeTopBarItem(showing: target))
    }

    func dropTopBarTransition() {
        topBarTransitionID = nil
        topBar.endCrossfade(isCancelled: true)
    }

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
