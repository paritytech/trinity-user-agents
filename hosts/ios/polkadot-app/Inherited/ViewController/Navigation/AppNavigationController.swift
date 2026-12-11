import DesignSystem
import UIKit
import UIKitExt

protocol HiddableBarWhenPushed: AnyObject {}

protocol NavigationBarHiding: AnyObject {
    var hidesNavigationBar: Bool { get }

    /// Whether the bar switches at once, rather than slides, when this screen pushes one that
    /// shows it and when it is popped back to.
    ///
    /// The system draws a screen's top scroll edge effect for whichever bar is on screen as a
    /// transition starts. A sliding bar leaves the incoming chat sharp for the whole push, and
    /// on a pop it blurs the returning list to its own height, which drops to the status strip's
    /// in one frame when the bar goes. Switched at once, each screen carries its own blur through
    /// the transition: on a push the bar is put on screen transparent and fades in, and on a pop
    /// it goes at once while a snapshot of the leaving screen, its bar included, slides out.
    var switchesNavigationBarAtOnce: Bool { get }
}

extension NavigationBarHiding {
    var switchesNavigationBarAtOnce: Bool { false }
}

protocol NavigationDependable: AnyObject {
    var navigationControlling: NavigationControlling? { get set }
}

protocol NavigationControlling: AnyObject {
    var isNavigationBarHidden: Bool { get }

    func setNavigationBarHidden(_ hidden: Bool, animated: Bool)
}

protocol AppNavigationControllerTransitionObserving: AnyObject {
    func appNavigationController(
        _ navigationController: AppNavigationController,
        willShow viewController: UIViewController,
        animated: Bool
    )
    func appNavigationController(
        _ navigationController: AppNavigationController,
        didShow viewController: UIViewController,
        animated: Bool
    )
}

class AppNavigationController: UINavigationController {
    weak var transitionObserver: AppNavigationControllerTransitionObserving?

    var closeButtonImage: UIImage = .buttonClose

    /// Called once a presented stack leaves the screen for good: dismissed
    /// by the user, by code, or along with the controller that presented it.
    var onDismiss: (() -> Void)?

    var barSettings: NavigationBarSettings = .defaultSettings {
        didSet {
            applyBarStyle()
        }
    }

    var scrollEdgeBarSettings: NavigationBarSettings? {
        didSet {
            applyBarStyle()
        }
    }

    override func viewDidLoad() {
        super.viewDidLoad()

        setup()

        interactivePopGestureRecognizer?.delegate = nil
    }

    override var childForStatusBarStyle: UIViewController? {
        topViewController
    }

    override init(
        rootViewController: UIViewController
    ) {
        super.init(rootViewController: rootViewController)
        setupBackButtonItem(for: rootViewController)
    }

    @available(*, unavailable)
    required init?(coder _: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    override func viewWillAppear(_ animated: Bool) {
        super.viewWillAppear(animated)

        insertCloseButtonToRootIfNeeded()
    }

    override func viewDidDisappear(_ animated: Bool) {
        super.viewDidDisappear(animated)

        guard isBeingDismissed || presentingViewController == nil else { return }

        onDismiss?()
        onDismiss = nil
    }

    override func setViewControllers(_ viewControllers: [UIViewController], animated: Bool) {
        viewControllers.forEach { setupBackButtonItem(for: $0) }
        super.setViewControllers(viewControllers, animated: animated)
    }

    func pushViewControllerWithCloseButton(_ viewController: UIViewController, animated: Bool) {
        if barSettings.shouldSetCloseButton {
            let closeItem = UIBarButtonItem(
                image: closeButtonImage.withRenderingMode(.alwaysTemplate),
                style: .plain,
                target: self,
                action: #selector(actionClose)
            )
            viewController.navigationItem.leftBarButtonItem = closeItem
        }
        pushViewController(viewController, animated: animated)
    }

    func applyBarStyle() {
        let tint = resolvedTintColor()
        navigationBar.tintColor = tint
        navigationBar.standardAppearance = themedAppearance(
            from: barSettings,
            tint: tint
        )
        navigationBar.scrollEdgeAppearance = themedAppearance(
            from: scrollEdgeBarSettings ?? barSettings,
            tint: tint
        )
    }

    /// Called as the stack is about to show `viewController`, so a subclass can follow the stack.
    func navigationWillShow(_: UIViewController) {}

    /// Dismisses the stack, or completes at once when it is not on screen.
    /// Anything presented over the stack goes with it.
    func dismissIfPresented(completion: @escaping () -> Void) {
        guard let presentingViewController, !isBeingDismissed else {
            completion()
            return
        }
        presentingViewController.dismiss(animated: true, completion: completion)
    }
}

// MARK: - Private

private extension AppNavigationController {
    func setup() {
        delegate = self

        view.backgroundColor = .bgSurfaceMain

        applyBarStyle()

        registerForTraitChanges([DSThemeTrait.self]) { (controller: AppNavigationController, _) in
            controller.applyBarStyle()
        }
    }

    func themedAppearance(from settings: NavigationBarSettings, tint: UIColor?) -> UINavigationBarAppearance {
        let appearance = settings.barAppearance

        guard
            let tint,
            let backImage = settings.style.backImage
        else { return appearance }

        let tinted = backImage.withTintColor(tint, renderingMode: .alwaysOriginal)
        appearance.setBackIndicatorImage(tinted, transitionMaskImage: tinted)

        return appearance
    }

    func resolvedTintColor() -> UIColor? {
        guard barSettings.style.tintColor != nil else { return nil }

        return .fgPrimary.resolvedColor(with: traitCollection)
    }

    func updateNavigationBarState(in viewController: UIViewController) {
        let isHidden = viewController is HiddableBarWhenPushed
            || (viewController as? NavigationBarHiding)?.hidesNavigationBar == true
        let leavingScreen = transitionCoordinator?.viewController(forKey: .from)
        if
            !isHidden,
            (leavingScreen as? NavigationBarHiding)?.switchesNavigationBarAtOnce == true,
            viewControllers.last === viewController,
            let transitionCoordinator {
            showNavigationBarFadingIn(alongside: transitionCoordinator)
        } else if
            isHidden,
            !isNavigationBarHidden,
            (viewController as? NavigationBarHiding)?.switchesNavigationBarAtOnce == true,
            let leavingScreen,
            !viewControllers.contains(leavingScreen),
            let transitionCoordinator {
            hideNavigationBarBehindSnapshot(of: leavingScreen, alongside: transitionCoordinator)
        } else {
            setNavigationBarHidden(isHidden, animated: true)
        }

        guard
            let navigationDependable = viewController as? NavigationDependable
        else {
            return
        }
        navigationDependable.navigationControlling = self
    }

    /// Puts the bar on screen at once, transparent, and fades it in with the transition.
    ///
    /// On screen from the start, the bar lets the incoming screen's top scroll edge effect run
    /// through the push; faded in, its items do not appear at once over the outgoing screen.
    func showNavigationBarFadingIn(alongside coordinator: UIViewControllerTransitionCoordinator) {
        setNavigationBarHidden(false, animated: false)
        navigationBar.alpha = 0
        coordinator.animate(alongsideTransition: { [navigationBar] _ in
            navigationBar.alpha = 1
        }, completion: { [navigationBar] _ in
            navigationBar.alpha = 1
        })
    }

    /// Hides the bar at once as `leavingScreen` is popped, with a snapshot of it, bar included,
    /// sliding out in its place.
    func hideNavigationBarBehindSnapshot(
        of leavingScreen: UIViewController,
        alongside coordinator: UIViewControllerTransitionCoordinator
    ) {
        guard let snapshot = view.snapshotView(afterScreenUpdates: false) else {
            setNavigationBarHidden(true, animated: true)
            return
        }
        snapshot.isUserInteractionEnabled = false
        snapshot.frame = leavingScreen.view.convert(view.bounds, from: view)
        leavingScreen.view.addSubview(snapshot)
        setNavigationBarHidden(true, animated: false)
        coordinator.animate(alongsideTransition: nil) { [weak self] context in
            snapshot.removeFromSuperview()
            if context.isCancelled {
                self?.setNavigationBarHidden(false, animated: false)
            }
        }
    }

    func setupBackButtonItem(for viewController: UIViewController) {
        let mode = UINavigationItem.BackButtonDisplayMode.minimal

        guard viewController.navigationItem.backButtonDisplayMode != mode else { return }

        viewController.navigationItem.backButtonDisplayMode = mode
    }

    func insertCloseButtonToRootIfNeeded() {
        guard
            barSettings.shouldSetCloseButton,
            presentingViewController != nil,
            let rootViewController = viewControllers.first,
            rootViewController.navigationItem.leftBarButtonItem == nil
        else {
            return
        }
        let closeItem = UIBarButtonItem(
            image: closeButtonImage,
            style: .plain,
            target: self,
            action: #selector(actionClose)
        )
        rootViewController.navigationItem.leftBarButtonItem = closeItem
    }

    @objc func actionClose() {
        presentingViewController?.dismiss(animated: true, completion: nil)
    }
}

// MARK: - UINavigationControllerDelegate

extension AppNavigationController: UINavigationControllerDelegate {
    func navigationController(
        _: UINavigationController,
        willShow viewController: UIViewController,
        animated: Bool
    ) {
        updateNavigationBarState(in: viewController)
        setupBackButtonItem(for: viewController)
        navigationWillShow(viewController)
        transitionObserver?.appNavigationController(
            self,
            willShow: viewController,
            animated: animated
        )

        guard viewControllers.count == 1 else {
            return
        }
        insertCloseButtonToRootIfNeeded()
    }

    func navigationController(
        _: UINavigationController,
        didShow viewController: UIViewController,
        animated: Bool
    ) {
        transitionObserver?.appNavigationController(
            self,
            didShow: viewController,
            animated: animated
        )
    }
}

// MARK: - NavigationControlling

extension AppNavigationController: NavigationControlling {}

private extension NavigationBarSettings {
    var barAppearance: UINavigationBarAppearance {
        let appearance = UINavigationBarAppearance()

        if #available(iOS 26.0, *) {
            appearance.configureWithTransparentBackground()
        } else if let backgroundColor = style.backgroundColor {
            appearance.configureWithOpaqueBackground()
            appearance.backgroundColor = backgroundColor
            appearance.backgroundEffect = style.backgroundEffect
            appearance.shadowImage = style.shadow
            appearance.shadowColor = style.shadowColor
        } else {
            appearance.configureWithTransparentBackground()
        }

        let back = style.backImage
        appearance.setBackIndicatorImage(back, transitionMaskImage: back)

        if let titleAttributes = style.titleAttributes {
            appearance.titleTextAttributes = titleAttributes
        }

        if let titleAttributes = style.largeTitleAttributes {
            appearance.largeTitleTextAttributes = titleAttributes
        }

        return appearance
    }
}

extension AppNavigationController: ControllerBackedProtocol {}

extension AppNavigationController {
    /// `root` in a stack shown as a native page sheet, the bar drawn over
    /// the sheet's own `background`.
    static func pageSheet(root: UIViewController, background: UIColor) -> AppNavigationController {
        let sheet = AppNavigationController(rootViewController: root)
        sheet.barSettings = .transparentSettings
        sheet.view.backgroundColor = background
        sheet.modalPresentationStyle = .pageSheet
        return sheet
    }
}
