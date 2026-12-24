import DesignSystem
import UIKit
import UIKitExt

protocol HiddableBarWhenPushed: AnyObject {}

protocol NavigationBarHiding: AnyObject {
    var hidesNavigationBar: Bool { get }
}

extension UIViewController {
    /// Whether an `AppNavigationController` shows its navigation bar above this screen. A screen without it has the
    /// Top bar when it is in the tab container.
    var showsSystemNavigationBar: Bool {
        !(self is HiddableBarWhenPushed) && (self as? NavigationBarHiding)?.hidesNavigationBar != true
    }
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

    /// What the Top bar adds to the top safe area of each screen that has it. Zero in a stack outside the tab
    /// container. Each screen carries its own inset, so both screens of a transition keep theirs.
    var topBarSafeAreaHeight: CGFloat = 0 {
        didSet {
            viewControllers.forEach(applyTopBarSafeArea)
        }
    }

    private var contentBackSwipeDelegate: UIGestureRecognizerDelegate?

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
        viewControllers.forEach {
            setupBackButtonItem(for: $0)
            applyTopBarSafeArea(to: $0)
        }
        super.setViewControllers(viewControllers, animated: animated)
    }

    override func pushViewController(_ viewController: UIViewController, animated: Bool) {
        applyTopBarSafeArea(to: viewController)
        super.pushViewController(viewController, animated: animated)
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
        setNavigationBarHidden(!viewController.showsSystemNavigationBar, animated: true)

        guard
            let navigationDependable = viewController as? NavigationDependable
        else {
            return
        }
        navigationDependable.navigationControlling = self
    }

    func applyTopBarSafeArea(to viewController: UIViewController) {
        guard topBarSafeAreaHeight > 0, !viewController.showsSystemNavigationBar else { return }

        viewController.additionalSafeAreaInsets.top = topBarSafeAreaHeight
    }

    func updateContentBackSwipe() {
        guard #available(iOS 26, *), topBarSafeAreaHeight > 0 else { return }

        let swipeDelegate = contentBackSwipeDelegate as? HiddenBarBackSwipeDelegate
            ?? HiddenBarBackSwipeDelegate(navigationController: self)
        contentBackSwipeDelegate = swipeDelegate
        swipeDelegate.followNavigationBar()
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
        updateContentBackSwipe()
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
