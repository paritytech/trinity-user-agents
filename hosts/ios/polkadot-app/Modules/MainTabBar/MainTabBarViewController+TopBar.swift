import PolkadotUI
import SnapKit
import UIKit

// MARK: - Installation

extension MainTabBarViewController {
    func installTopBar() {
        view.addSubview(topBar)
        topBar.snp.makeConstraints { make in
            make.leading.trailing.top.equalToSuperview()
            make.bottom.equalTo(view.safeAreaLayoutGuide.snp.top).offset(TopBarView.safeAreaHeight)
        }

        topBar.onStatusBarStyleChange = { [weak self] in
            self?.setNeedsStatusBarAppearanceUpdate()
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
    func refreshTopBar(
        showing screen: UIViewController? = nil,
        fadeDuration: TimeInterval = TopBarView.titleFadeDuration
    ) {
        topBar.bind(makeTopBarItem(showing: screen ?? selectedScreen), fadeDuration: fadeDuration)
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
            guard let screen, screen.navigationController?.viewControllers.first !== screen else {
                return TopBarItem(title: Self.topBarTitle(for: tabs[index]))
            }
            if let pocketItem = screen as? PocketItemScreen {
                return makeTopBarItem(for: pocketItem)
            }
            return screen.resolvedTopBarItem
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

// MARK: - Transitions

extension MainTabBarViewController {
    /// Gives the bar the content of the screen in `context`.
    func applyTopBar(for context: TabBarChromeContext) {
        guard context.tabController === container.selectedController else {
            return
        }
        refreshTopBar(showing: context.screen)
    }

    /// Changes the bar's content with a push or a pop. It follows the finger when the user drives the transition.
    func changeTopBar(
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

        changeTopBarContent(showing: target, alongside: coordinator)

        animateWithTransition(
            coordinator,
            changes: { [weak self] in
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
                if context.isCancelled {
                    topBar.bindScrollEdge(toContentOf: landedScreen)
                }
            }
        )
    }

    /// Drops a transition that an unanimated change of its stack overtakes, so its end does not give the bar the
    /// content of a screen that is gone.
    func dropTopBarTransition(in navigationController: UINavigationController) {
        guard navigationController === container.selectedController else {
            return
        }
        dropTopBarTransition()
    }

    /// Follows a new Tab or product, and drops a transition that belongs to the one it replaces.
    func followMountedController() {
        dropTopBarTransition()
        topBar.bindScrollEdge(toContentOf: container.selectedController)
    }
}

private extension MainTabBarViewController {
    /// Gives the bar `target`'s content over a timed transition, or lays it out for the finger to fade in.
    func changeTopBarContent(
        showing target: UIViewController,
        alongside coordinator: UIViewControllerTransitionCoordinator
    ) {
        guard coordinator.isInteractive else {
            refreshTopBar(showing: target, fadeDuration: coordinator.transitionDuration)
            return
        }
        // A Pocket item keeps its title until the finger lets go.
        guard !(coordinator.viewController(forKey: .from) is PocketItemScreen) else {
            return
        }
        topBar.beginCrossfade(to: makeTopBarItem(showing: target))
    }

    func dropTopBarTransition() {
        topBarTransitionID = nil
        topBar.endCrossfade(isCancelled: true)
    }
}
