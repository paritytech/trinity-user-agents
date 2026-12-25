import DesignSystem
import PolkadotUI
import UIKit
import UIKitExt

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

    /// Called once a presented stack leaves the screen for good: dismissed
    /// by the user, by code, or along with the controller that presented it.
    var onDismiss: (() -> Void)?

    /// The bar above every screen of the stack. Set it before the stack is on screen.
    var bar: Bar = .stackTopBar {
        didSet {
            viewControllers.forEach(applyTopBarSafeArea)
        }
    }

    /// Nil until the stack appears, and in a stack whose `bar` is another one.
    var stackTopBar: StackTopBar?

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
        prepareStackTopBar()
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

        setNavigationBarHidden(bar != .system, animated: false)
        applyBarStyle()

        registerForTraitChanges([DSThemeTrait.self]) { (controller: AppNavigationController, _) in
            controller.applyBarStyle()
        }
    }

    func applyBarStyle() {
        let tint = UIColor.fgPrimary.resolvedColor(with: traitCollection)
        let appearance = UINavigationBarAppearance.systemBar(tint: tint)
        navigationBar.tintColor = tint
        navigationBar.standardAppearance = appearance
        navigationBar.scrollEdgeAppearance = appearance
    }

    func updateContentBackSwipe() {
        guard #available(iOS 26, *), bar != .system else { return }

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
            bar == .system,
            presentingViewController != nil,
            let rootViewController = viewControllers.first,
            rootViewController.navigationItem.leftBarButtonItem == nil
        else {
            return
        }
        let closeItem = UIBarButtonItem(
            image: .buttonClose,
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
        setNavigationBarHidden(bar != .system, animated: false)
        setupBackButtonItem(for: viewController)
        navigationWillShow(viewController)
        stackTopBar?.follow(viewController, animated: animated)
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
        stackTopBar?.show(viewController)
        transitionObserver?.appNavigationController(
            self,
            didShow: viewController,
            animated: animated
        )
    }
}

private extension UINavigationBarAppearance {
    static func systemBar(tint: UIColor) -> UINavigationBarAppearance {
        let appearance = UINavigationBarAppearance()
        let backImage: UIImage

        if #available(iOS 26.0, *) {
            appearance.configureWithTransparentBackground()
            backImage = .buttonBack
        } else {
            appearance.configureWithOpaqueBackground()
            appearance.backgroundColor = .bgSurfaceMain
            appearance.shadowColor = nil
            backImage = .buttonBack.withAlignmentRectInsets(.left(-8))
        }

        let tintedBackImage = backImage.withTintColor(tint, renderingMode: .alwaysOriginal)
        appearance.setBackIndicatorImage(tintedBackImage, transitionMaskImage: tintedBackImage)

        appearance.titleTextAttributes = [
            .font: UIFont.titleLarge,
            .foregroundColor: UIColor.fgPrimary
        ]

        return appearance
    }
}

extension AppNavigationController: ControllerBackedProtocol {}

extension AppNavigationController {
    /// `root` in a stack shown as a native page sheet, the bar drawn over
    /// the sheet's own `background`.
    static func pageSheet(root: UIViewController, background: UIColor) -> AppNavigationController {
        let sheet = AppNavigationController(rootViewController: root)
        sheet.view.backgroundColor = background
        sheet.modalPresentationStyle = .pageSheet
        return sheet
    }
}
