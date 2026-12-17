// swiftlint:disable file_length
import UIKit
import SwiftUI
import PolkadotUI
import SnapKit
import DesignSystem
import UIKitExt

final class MainTabBarViewController: UIViewController {
    let presenter: MainTabBarPresenterProtocol
    let viewFactory: TabFactoryProtocol
    let browserCoordinator: SPABrowserCoordinating
    let flowStateProvider: any SPAFlowStateProviding

    let chromeController = TabBarBottomChromeController()

    lazy var widgetController = TabBarWidgetController { [weak self] in
        guard let self else {
            return
        }
        updateWidgetLayout(for: chromeContext(for: container.selectedController))
    }

    private lazy var statusBarHost = UIHostingController(rootView: ChainConnectionStatusBarView(models: []))

    /// The rings sit at the trailing end of the full-width strip, so the tip anchors here
    /// rather than at the host view, whose centre is empty. Inset from the trailing edge so the
    /// popover is not clamped against the screen edge.
    private let chainStatusAnchorGuide = UILayoutGuide()

    private static let chainStatusAnchorInset: CGFloat = 26
    private static let statusTitleSpacing = DSSpacings.small

    private var chainStatusAnchorWidth: Constraint?
    private var statusTitleLeading: Constraint?
    private var statusTitleCenterY: Constraint?

    private let statusBarTitleButton = StatusBarTitleButton()
    private let statusStripContainer = StatusStripContainerView()

    lazy var container = TabBarContainer(hostController: self)

    private var tabs: [TabBarItem] = []
    private var controllerByItem: [TabBarItem: UIViewController] = [:]
    var spaChipViewModels: [SPATabChipViewModel] = []
    var productGamePill: ProductGamePillViewModel?

    /// The live scan panel. Nil while the centre control has no content.
    private weak var scanPanel: ScanPanelViewController?

    /// Set while a swipe on the centre button carries the panel toward Search, before it lands.
    private var isSearchSwipePending = false
    /// Set while the landing focuses search, so the bar's hide plays no feedback.
    private var isFocusingFromSwipe = false
    /// Set while a programmatic open carries the panel toward Search; the open's settle lands it.
    private var landsSearchOnOpen = false
    /// The Tab index the user tapped while an outgoing navigation transition was running.
    private var pendingSelectionIndex: Int?
    private(set) var isAlwaysShown = false

    init(
        presenter: MainTabBarPresenterProtocol,
        viewFactory: TabFactoryProtocol,
        browserCoordinator: SPABrowserCoordinating,
        flowStateProvider: any SPAFlowStateProviding
    ) {
        self.presenter = presenter
        self.viewFactory = viewFactory
        self.browserCoordinator = browserCoordinator
        self.flowStateProvider = flowStateProvider
        super.init(nibName: nil, bundle: nil)
    }

    @available(*, unavailable)
    required init?(coder _: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    override func viewDidLoad() {
        super.viewDidLoad()

        view.backgroundColor = .bgSurfaceMain

        installStatusBar()

        installChromeController()
        installWidgets()

        chromeController.statusStripAnchorProvider = { [weak self] in self?.chainStatusAnchorGuide }
        chromeController.makeCenterContent = { [weak self] in self?.makeScanPanel() }
        chromeController.contentHeightForCenterPanel = { [weak self] panelWidth in
            let unfocusedHeight = ScanPanelViewLayout.declaredHeight(forPanelWidth: panelWidth)
            guard let self else {
                return .fits(unfocusedHeight)
            }
            return isSearchSwipePending
                ? .fill
                : scanPanel?.declaredContentHeight(forPanelWidth: panelWidth) ?? .fits(unfocusedHeight)
        }
        chromeController.onCenterPanelWillClose = { [weak self] in
            self?.cancelSearchSwipe()
            self?.scanPanel?.prepareForClose()
        }
        chromeController.onCenterPanelSwipeOpenBegan = { [weak self] in self?.beginSearchSwipe() }
        chromeController.onCenterPanelSwipeOpenLanding = { [weak self] in self?.landSearchSwipe() }

        // Close does not stop capture: the panel's teardown releases the camera, and an explicit stop
        // here can race the preview layer's session attach.
        chromeController.onCenterPanelDidChangeOpen = { [weak self] isOpen in
            if !isOpen {
                self?.cancelSearchSwipe()
            } else if self?.landsSearchOnOpen == true {
                self?.landSearchSwipe()
            }
            guard isOpen else { return }
            self?.scanPanel?.setCaptureActive(true)
        }

        chromeController.onSelect = { [weak self] index, isReselection in
            self?.handleSelection(index: index, isReselection: isReselection)
        }

        chromeController.onConnectionStatusTapped = { [weak self] in
            self?.chromeController.setPanel(nil)
            self?.presenter.didRequestConnectionStatus()
        }

        chromeController.onSettingsTapped = { [weak self] in
            self?.chromeController.setPanel(nil)
            self?.presenter.didRequestSettings()
        }

        chromeController.onChipTapped = { [weak self] id in
            _ = self?.mountExistingTab { $0.id == id }
        }

        chromeController.onChipCloseRequested = { [weak self] id in
            self?.closeSPA(tabId: id)
        }

        container.onContentInsetInvalidated = { [weak self] in
            guard let self else {
                return
            }
            applyWidgetLayout(for: chromeContext(for: container.selectedController))
            bindScrollEdgeInteraction()
        }

        chromeController.onBottomClearanceInvalidated = { [weak self] in
            guard let self else {
                return
            }
            applyWidgetLayout(for: chromeContext(for: container.selectedController))
        }

        chromeController.onDockletStateCommitted = { [weak self] in
            self?.applyDockletStateCommitted()
        }

        presenter.setup()
    }

    override func viewSafeAreaInsetsDidChange() {
        super.viewSafeAreaInsetsDidChange()

        statusTitleLeading?.update(offset: ChainConnectionStatusBarView.horizontalPadding)
        statusTitleCenterY?.update(offset: -Self.statusTitleCenterInset)
        applyWidgetLayout(for: chromeContext(for: container.selectedController))
    }

    override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        super.pressesBegan(presses, with: event)
        chromeController.foldController.recordKeyPress()
    }

    override var childForStatusBarStyle: UIViewController? {
        container.selectedController
    }

    override var childForHomeIndicatorAutoHidden: UIViewController? {
        container.selectedController
    }

    override var supportedInterfaceOrientations: UIInterfaceOrientationMask {
        container.selectedController?.supportedInterfaceOrientations ?? super.supportedInterfaceOrientations
    }
}

// MARK: - Private

private extension MainTabBarViewController {
    func installStatusBar() {
        additionalSafeAreaInsets.top = ChainConnectionStatusBarView.preferredHeight

        view.addSubview(statusStripContainer)
        statusStripContainer.snp.makeConstraints { make in
            make.leading.trailing.top.equalToSuperview()
            make.bottom.equalTo(view.safeAreaLayoutGuide.snp.top)
        }

        addChild(statusBarHost)
        statusBarHost.view.backgroundColor = .clear
        statusStripContainer.addSubview(statusBarHost.view)
        statusBarHost.view.snp.makeConstraints { make in
            make.leading.trailing.equalToSuperview()
            make.bottom.equalTo(view.safeAreaLayoutGuide.snp.top)
        }

        statusBarHost.view.addLayoutGuide(chainStatusAnchorGuide)
        chainStatusAnchorGuide.snp.makeConstraints { make in
            make.trailing.equalTo(statusBarHost.view).offset(-Self.chainStatusAnchorInset)
            make.top.bottom.equalTo(statusBarHost.view)
            chainStatusAnchorWidth = make.width.equalTo(1).constraint
        }

        statusStripContainer.addSubview(statusBarTitleButton)
        statusBarTitleButton.snp.makeConstraints { make in
            statusTitleLeading = make.leading.equalTo(statusBarHost.view)
                .offset(ChainConnectionStatusBarView.horizontalPadding).constraint
            statusTitleCenterY = make.centerY.equalTo(statusBarHost.view.snp.bottom)
                .offset(-Self.statusTitleCenterInset).constraint
            make.trailing.lessThanOrEqualTo(chainStatusAnchorGuide.snp.leading)
                .offset(-Self.statusTitleSpacing)
            make.height.equalTo(ChainConnectionStatusBarView.preferredHeight)
        }

        statusBarHost.didMove(toParent: self)
    }

    static var statusTitleCenterInset: CGFloat {
        ChainConnectionStatusBarView.bottomPadding + ChainConnectionStatusBarView.preferredHeight / 2
    }

    func makeStatusBarTitleViewModel(showing screen: UIViewController?) -> StatusBarTitleViewModel {
        switch container.selection {
        case let .spa(tabId):
            let provider = container.selectedController as? StatusBarTitleProviding
            return StatusBarTitleViewModel(
                title: provider?.statusBarTitle ?? spaChipViewModels.first { $0.id == tabId }?.name ?? "",
                showsLogo: true,
                menu: provider?.makeStatusBarMenu(),
                backAction: nil
            )
        case let .tab(index):
            guard tabs.indices.contains(index) else {
                return StatusBarTitleViewModel(title: "", showsLogo: false, menu: nil, backAction: nil)
            }
            let item = tabs[index]
            if item == .wallet, let navigation = container.selectedController as? UINavigationController {
                return makeWalletStatusBarTitleViewModel(navigation: navigation, showing: screen)
            }
            return StatusBarTitleViewModel(
                title: Self.statusBarTitle(for: item),
                showsLogo: false,
                menu: nil,
                backAction: nil
            )
        }
    }

    func makeWalletStatusBarTitleViewModel(
        navigation: UINavigationController,
        showing screen: UIViewController?
    ) -> StatusBarTitleViewModel {
        let shown = screen ?? navigation.topViewController
        let openItem = shown as? PocketItemScreen
        let backAction: (() -> Void)? = openItem == nil
            ? nil
            : { [weak navigation] in navigation?.popViewController(animated: true) }
        return StatusBarTitleViewModel(
            title: (openItem ?? navigation.nearestPocketItem)?.statusStripTitle ?? Self.statusBarTitle(for: .wallet),
            showsLogo: false,
            menu: nil,
            backAction: backAction
        )
    }

    static func statusBarTitle(for item: TabBarItem) -> String {
        switch item {
        case .chat: String(localized: .chatMainTitle)
        case .wallet,
             .browse,
             .settings: String(localized: item.title)
        }
    }

    func installChromeController() {
        addChild(chromeController)
        view.addSubview(chromeController.view)

        chromeController.view.snp.makeConstraints { make in
            make.edges.equalToSuperview()
        }
        chromeController.didMove(toParent: self)
    }

    func installWidgets() {
        widgetController.install(in: view, below: chromeController.view)
    }

    func chromeContext(for controller: UIViewController?) -> TabBarChromeContext {
        if case .spa = container.selection, let spa = container.selectedController {
            return .spa(spa)
        }

        guard
            let navigation = controller as? UINavigationController,
            let top = navigation.topViewController
        else {
            return TabBarChromeContext(
                tabController: controller,
                contentController: controller,
                foldDerived: .none,
                screen: controller
            )
        }
        return chromeContext(tabController: navigation, stack: navigation.viewControllers, showing: top)
    }

    /// Animates the widgets and the Clearance together for a Docklet state committed in place. A main scroll view
    /// keeps its distance from the bottom edge when the Clearance moves that edge, so its last row moves with it.
    func applyDockletStateCommitted() {
        let mainScrollView = container.selectedController?.viewIfLoaded?.mainScrollView
        let positionBefore = mainScrollView?.bottomPosition

        DSTabBarStyle.animateCenterChange(in: view) {
            self.applyWidgetLayout(for: self.chromeContext(for: self.container.selectedController))
            self.view.layoutIfNeeded()
            guard
                let mainScrollView,
                let positionBefore,
                let positionAfter = mainScrollView.bottomPosition
            else {
                return
            }
            let bottomShift = abs(positionAfter.bottomOffset - positionBefore.bottomOffset)
            if bottomShift > 0, positionBefore.distanceToBottom <= bottomShift {
                mainScrollView.keepDistanceToBottom(positionBefore.distanceToBottom)
            }
        }
    }

    func handleReselection() {
        switch TabBarReselectionPolicy.action(for: container.selectedController) {
        case let .popToRoot(navigation):
            navigation.popToRootViewController(animated: true)
        case let .scrollToTop(target):
            scrollToTop(in: target)
        case .ignore:
            break
        }
    }

    func scrollToTop(in target: UIViewController) {
        guard let scrollView = target.viewIfLoaded?.mainScrollView else {
            return
        }

        scrollView.scrollToTopIfNeeded()
    }
}

// MARK: - Selection

extension MainTabBarViewController {
    func handleSelection(index: Int, isReselection: Bool) {
        chromeController.setPanel(nil)

        guard tabs.indices.contains(index) else { return }

        guard !isReselection || container.selection.isSPA else {
            handleReselection()
            return
        }

        selectWhenOutgoingTransitionEnds(index: index)
    }
}

private extension MainTabBarViewController {
    /// Applies a Tab switch once the outgoing tab's navigation transition has finished.
    /// A transition must not finish off screen: UIKit then skips `didMove(toParent:)` on the
    /// popped screen, so that screen never clears its state.
    func selectWhenOutgoingTransitionEnds(index: Int) {
        guard let coordinator = (container.selectedController as? UINavigationController)?.transitionCoordinator else {
            container.select(index: index)
            refreshChrome()
            return
        }

        let wasPending = pendingSelectionIndex != nil
        pendingSelectionIndex = index
        guard !wasPending else { return }

        coordinator.animate(alongsideTransition: nil) { [weak self] _ in
            guard let self, let pendingIndex = pendingSelectionIndex else { return }
            pendingSelectionIndex = nil
            selectWhenOutgoingTransitionEnds(index: pendingIndex)
        }
    }
}

// MARK: - MainTabBarViewProtocol

extension MainTabBarViewController: MainTabBarViewProtocol {
    func show(slots: [TabBarSlot], selecting tab: TabBarItem) {
        let content = slots.compactMap(\.tab).compactMap { item in
            viewFactory.view(for: item).map { (item: item, controller: $0) }
        }
        content.forEach { entry in
            controllerByItem[entry.item] = entry.controller
            (entry.controller as? AppNavigationController)?.transitionObserver = self
        }

        tabs = content.map(\.item)

        let index = tabs.firstIndex(of: tab) ?? 0

        chromeController.setItems(slots)
        chromeController.setSelectedIndex(index)
        container.setControllers(content.map(\.controller), selecting: index)
        refreshChrome()
    }

    func select(tab: TabBarItem) {
        chromeController.setPanel(nil)

        guard let index = tabs.firstIndex(of: tab) else { return }

        chromeController.setSelectedIndex(index)
        container.select(index: index)
        refreshChrome()
    }

    func setLabels(visible: Bool) {
        chromeController.setLabels(visible: visible)
    }

    func setAlwaysShown(_ isOn: Bool) {
        isAlwaysShown = isOn
        chromeController.setAlwaysShown(isOn)
    }

    func setSettingsSheetOpen(_ isOpen: Bool) {
        chromeController.setSettingsSheetOpen(isOpen)
    }

    func view(for tab: TabBarItem) -> UIViewController? {
        controllerByItem[tab]
    }

    func showSPATabs(_ viewModels: [SPATabChipViewModel]) {
        spaChipViewModels = viewModels
        applyChips()
        refreshStatusBarTitle()
    }

    func showChainStatus(_ models: [ChainConnectionStatusViewModel]) {
        statusBarHost.rootView = ChainConnectionStatusBarView(models: models)
        let width = max(1, ChainConnectionStatusBarView.ringsWidth(count: models.count))
        chainStatusAnchorWidth?.update(offset: width)
        #if !FEATURE_PRODUCTS
            chromeController.setChainStatus(models)
        #endif
    }

    func showProductGamePill(_ viewModel: ProductGamePillViewModel?) {
        productGamePill = viewModel
        applyProductGamePill()
    }

    func showSettingsAttention(_ isVisible: Bool) {
        chromeController.setSettingsAttention(isVisible)
    }
}

// MARK: - Scan panel

extension MainTabBarViewController {
    /// Opens the scan panel with its search field focused.
    func openContactSearch() {
        if chromeController.panelController.open == .content(.scan), let scanPanel {
            scanPanel.focusSearch()
            return
        }
        beginSearchSwipe()
        landsSearchOnOpen = true
        chromeController.openPanelShowingDocklet(.content(.scan))
    }

    func openBackupSettings() {
        chromeController.setPanel(nil)
        presenter.didRequestBackupSettings()
    }

    func closeScanPanel() {
        chromeController.closeCenterPanel(duration: nil)
    }

    func makeScanPanel() -> UIViewController? {
        let controller = viewFactory.makeScanController()
        scanPanel = controller
        controller?.setCaptureActive(false)

        // Opening the chat selects its tab, and tab selection already closes the panel, so this
        // path does not close it again.
        controller?.onChatFound = { [weak self] model in
            self?.presenter.didFindChat(model)
        }
        controller?.onContentHeightChanged = { [weak self] in
            self?.chromeController.refreshCenterContentHeight()
        }
        controller?.onSearchFocusChanged = { [weak self] focused in
            guard let self else {
                return
            }
            chromeController.setBarHidden(focused, playsFeedback: !isFocusingFromSwipe)
        }
        if isSearchSwipePending {
            controller?.setSearchPending(true)
        }
        return controller
    }
}

private extension MainTabBarViewController {
    var isSettingsTabSelected: Bool {
        guard let index = tabs.firstIndex(of: .settings) else {
            return false
        }
        return container.selection == .tab(index)
    }

    func beginSearchSwipe() {
        isSearchSwipePending = true
        scanPanel?.setSearchPending(true)
        chromeController.refreshCenterContentHeight()
    }

    func landSearchSwipe() {
        isSearchSwipePending = false
        landsSearchOnOpen = false
        isFocusingFromSwipe = true
        scanPanel?.focusSearch()
        isFocusingFromSwipe = false
    }

    /// Drops a swipe that did not land, and returns the scan panel to the Scan state's layout.
    func cancelSearchSwipe() {
        isSearchSwipePending = false
        landsSearchOnOpen = false
        scanPanel?.setSearchPending(false)
    }
}

extension MainTabBarViewController {
    func bindScrollEdgeInteraction() {
        statusStripContainer.bindScrollEdge(toContentOf: container.selectedController)
    }

    func refreshChrome() {
        applyChrome(chromeContext(for: container.selectedController))
        applyChips()
    }

    func applyChrome(_ context: TabBarChromeContext) {
        chromeController.setSettingsTabSelected(isSettingsTabSelected)
        chromeController.apply(context)
        applyWidgetLayout(for: context)
        refreshStatusBarTitle(showing: context.screen)
    }

    /// `screen` is the screen being shown. Nil reads the top of the selected Wallet stack.
    func refreshStatusBarTitle(showing screen: UIViewController? = nil) {
        statusBarTitleButton.bind(viewModel: makeStatusBarTitleViewModel(showing: screen))
    }

    /// Crossfades the title to `screen`'s over `duration`, so it changes with the transition rather than after it.
    func crossfadeStatusBarTitle(showing screen: UIViewController, duration: TimeInterval) {
        UIView.transition(
            with: statusBarTitleButton,
            duration: duration,
            options: [.transitionCrossDissolve, .allowUserInteraction]
        ) {
            self.refreshStatusBarTitle(showing: screen)
        }
    }
}

// MARK: - Navigation Stack

private extension UINavigationController {
    /// The topmost Pocket item on the stack, at the top or below a deeper screen.
    var nearestPocketItem: PocketItemScreen? {
        viewControllers.reversed().lazy.compactMap { $0 as? PocketItemScreen }.first
    }
}

// MARK: - Main Scroll View

private extension UIView {
    /// The scroll view a tab reselection or a Clearance change acts on.
    var mainScrollView: UIScrollView? {
        var candidates: [MainScrollViewCandidate] = []
        collectMainScrollViewCandidates(root: self, depth: 0, into: &candidates)

        guard let largestArea = candidates.map(\.visibleArea).max() else {
            return nil
        }

        return candidates
            .filter { $0.visibleArea >= largestArea * MainScrollViewCandidate.dominanceRatio }
            .min(by: MainScrollViewCandidate.isOrderedBefore)?
            .scrollView
    }

    func collectMainScrollViewCandidates(
        root: UIView,
        depth: Int,
        into candidates: inout [MainScrollViewCandidate]
    ) {
        guard !isHidden, alpha > MainScrollViewCandidate.minimumAlpha else {
            return
        }

        if let scrollView = self as? UIScrollView,
           let candidate = scrollView.mainScrollViewCandidate(in: root, depth: depth) {
            candidates.append(candidate)
        }

        for subview in subviews {
            subview.collectMainScrollViewCandidates(root: root, depth: depth + 1, into: &candidates)
        }
    }
}

private extension UIScrollView {
    static var positionTolerance: CGFloat { 0.5 }

    var bottomOffset: CGFloat {
        contentSize.height - bounds.height + adjustedContentInset.bottom
    }

    func scrollToTopIfNeeded() {
        let top = -adjustedContentInset.top

        guard contentOffset.y > top + Self.positionTolerance else {
            return
        }

        setContentOffset(CGPoint(x: contentOffset.x, y: top), animated: true)
    }

    /// The offset that rests a scroll view at its bottom edge, and how far it sits above that offset. Nil when its
    /// content fits in the visible height.
    var bottomPosition: (bottomOffset: CGFloat, distanceToBottom: CGFloat)? {
        let top = -adjustedContentInset.top
        let bottom = bottomOffset

        guard bottom > top + Self.positionTolerance else {
            return nil
        }

        return (bottom, max(0, bottom - contentOffset.y))
    }

    /// Scrolls a view to sit `distance` above its bottom edge, without animation, so the caller's animation carries
    /// it there.
    func keepDistanceToBottom(_ distance: CGFloat) {
        let top = -adjustedContentInset.top
        let offsetY = max(top, bottomOffset - distance)
        contentOffset = CGPoint(x: contentOffset.x, y: offsetY)
    }

    func mainScrollViewCandidate(in root: UIView, depth: Int) -> MainScrollViewCandidate? {
        guard scrollsToTop, let area = visibleArea(in: root) else {
            return nil
        }

        let inset = adjustedContentInset
        let tolerance = Self.positionTolerance
        let scrollsVertically = contentSize.height > bounds.height - inset.top - inset.bottom + tolerance
        let scrollsHorizontally = contentSize.width > bounds.width - inset.left - inset.right + tolerance

        guard scrollsVertically || !scrollsHorizontally else {
            return nil
        }

        return MainScrollViewCandidate(
            scrollView: self,
            visibleArea: area,
            scrollsVertically: scrollsVertically,
            depth: depth
        )
    }

    func visibleArea(in root: UIView) -> CGFloat? {
        let visible = convert(bounds, to: root).intersection(root.bounds)

        guard
            !visible.isNull,
            visible.width > Self.positionTolerance,
            visible.height > Self.positionTolerance
        else {
            return nil
        }

        return visible.width * visible.height
    }
}

private struct MainScrollViewCandidate {
    static var dominanceRatio: CGFloat { 0.5 }
    static var minimumAlpha: CGFloat { 0.01 }

    let scrollView: UIScrollView
    let visibleArea: CGFloat
    let scrollsVertically: Bool
    let depth: Int

    static func isOrderedBefore(_ lhs: Self, _ rhs: Self) -> Bool {
        if lhs.scrollsVertically != rhs.scrollsVertically {
            return lhs.scrollsVertically
        }

        if lhs.visibleArea != rhs.visibleArea {
            return lhs.visibleArea > rhs.visibleArea
        }

        return lhs.depth < rhs.depth
    }
}
