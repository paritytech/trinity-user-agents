import DesignSystem
import FoundationExt
import PolkadotUI
import Products
import func TrUAPIHost.productContentScheme
import SwiftUI
import UIKit
import UIKitExt
import WebKit

/// A product shown as a one-shot sheet, without the browser chrome: no top pills, no collapse, no minimize.
final class SPASimplifiedViewController: UIViewController, ViewHolder {
    typealias RootViewType = SPASimplifiedViewLayout

    let presenter: SPAPresenterProtocol
    let configuration: SPAConfiguration
    let hostProvider: ProductHostProviding

    private let schemeHandlerProxy: SchemeHandlerProxy
    private let logger: LoggerProtocol

    private var titleObservation: NSKeyValueObservation?
    private var didSetupWebViewLayout = false
    private lazy var chainStatusHost = UIHostingController(rootView: ChainConnectionStatusBarView(models: []))
    private var loadFailure: ErrorContent?
    private var loadingStartedAt: Date?
    private var pendingFailureTask: Task<Void, Never>?
    private lazy var loadIndicator = SPALoadIndicator(
        progressView: rootView.loadProgressView,
        statusLabel: rootView.loadStatusLabel
    )

    init(
        presenter: SPAPresenterProtocol,
        configuration: SPAConfiguration,
        schemeHandlerProxy: SchemeHandlerProxy,
        logger: LoggerProtocol,
        hostProvider: ProductHostProviding
    ) {
        self.presenter = presenter
        self.configuration = configuration
        self.schemeHandlerProxy = schemeHandlerProxy
        self.logger = logger
        self.hostProvider = hostProvider
        super.init(nibName: nil, bundle: nil)
    }

    @available(*, unavailable)
    required init?(coder _: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    override func loadView() {
        let webViewConfiguration = WKWebViewConfiguration()

        webViewConfiguration.applicationNameForUserAgent = ProductUserAgent.applicationName
        webViewConfiguration.allowsInlineMediaPlayback = true
        webViewConfiguration.mediaTypesRequiringUserActionForPlayback = []

        webViewConfiguration.setURLSchemeHandler(
            schemeHandlerProxy,
            forURLScheme: productContentScheme()
        )
        view = SPASimplifiedViewLayout(webViewConfiguration: webViewConfiguration)
    }

    override func viewDidLoad() {
        super.viewDidLoad()

        setupNavigationBar()
        setupTitleObservation()
        setupJSEngine()
        setContentScrollView(rootView.webView.scrollView, for: .top)
    }

    override func viewWillAppear(_ animated: Bool) {
        super.viewWillAppear(animated)

        setupWebViewLayout()
    }

    override func viewIsAppearing(_ animated: Bool) {
        super.viewIsAppearing(animated)

        guard isEnteringScreen else { return }

        presenter.didBecomeVisible()
    }

    override func updateContentUnavailableConfiguration(
        using _: UIContentUnavailableConfigurationState
    ) {
        guard let loadFailure else {
            contentUnavailableConfiguration = nil
            return
        }

        contentUnavailableConfiguration = UIContentUnavailableConfiguration.titleSubtitle(
            with: loadFailure.title,
            subtitle: loadFailure.message
        )
    }

    deinit {
        titleObservation?.invalidate()
        pendingFailureTask?.cancel()
    }
}

// MARK: - Private

private extension SPASimplifiedViewController {
    enum Constants {
        static let minimumLoadingDuration: TimeInterval = 0.5
    }

    func display(loadFailure content: ErrorContent) {
        rootView.activityIndicatorView.stopAnimating()
        loadIndicator.stop()

        loadFailure = content
        setNeedsUpdateContentUnavailableConfiguration()
    }

    func setupJSEngine() {
        let navigationHandler: SPANavigationDecisionHandling =
            switch configuration.contentSource {
            case .dotNs:
                DotNsNavigationDecisionHandler(
                    baseHost: configuration.page.host,
                    hostProvider: hostProvider
                )
            case let .directURL(url):
                DirectURLNavigationDecisionHandler(baseURL: url)
            #if DEBUG
                case let .devServer(url, _):
                    DirectURLNavigationDecisionHandler(baseURL: url)
            #endif
            }

        let engine = SPAJSEngine(
            webView: rootView.webView,
            navigationDecisionHandler: navigationHandler,
            logger: logger
        )

        engine.onNavigationIntercepted = { [weak self] url in
            self?.presenter.didInterceptNavigation(to: url)
        }

        engine.onDeeplinkRequested = { [weak self] url in
            self?.presenter.didRequestDeeplink(url)
        }

        presenter.setup(engine: engine)
    }

    func setupNavigationBar() {
        if configuration.isRootScreen {
            setTitle(String(localized: .tabBrowse))
        }

        if configuration.showMoreButton, configuration.presentation == .pushed {
            setupMoreButton()
        }
    }

    func setupMoreButton() {
        let button = UIBarButtonItem(
            image: UIImage(systemName: "ellipsis"),
            style: .plain,
            target: self,
            action: #selector(onMoreTapped)
        )
        button.tintColor = .fgPrimary
        navigationItem.rightBarButtonItem = button
    }

    func setupTitleObservation() {
        guard configuration.title == nil, !configuration.isRootScreen else { return }

        titleObservation = rootView.webView.observe(\.title, options: .new) { [weak self] webView, _ in
            guard let title = webView.title, !title.isEmpty else { return }

            Task { @MainActor in
                self?.presenter.didUpdateWebViewTitle(title)
            }
        }
    }

    func setupWebViewLayout() {
        guard !didSetupWebViewLayout else { return }
        didSetupWebViewLayout = true

        if configuration.presentation == .fullScreen {
            setupFullScreenLayout()
        } else if configuration.presentation != .pushed {
            rootView.setupBrowserTabLayout()
        } else if configuration.isRootScreen {
            rootView.setupRootLayout()
        } else {
            rootView.setupDefaultLayout()
        }

        reserveCallBarSpace()
        registerForTraitChanges([MediaCallBarHeightTrait.self]) { (controller: SPASimplifiedViewController, _) in
            controller.reserveCallBarSpace()
        }
    }

    /// A presented screen does not inherit the space the tab bar container reserves.
    func reserveCallBarSpace() {
        let height = traitCollection.mediaCallBarHeight
        additionalSafeAreaInsets.top = height
        rootView.setPageBelowTopBars(height > 0)
    }

    func setupFullScreenLayout() {
        additionalSafeAreaInsets.top = ChainConnectionStatusBarView.preferredHeight
        addChild(chainStatusHost)
        chainStatusHost.view.backgroundColor = .clear
        rootView.setupFullScreenLayout(chainStatusView: chainStatusHost.view)
        chainStatusHost.didMove(toParent: self)

        refreshStatusStrip()
    }

    func refreshStatusStrip() {
        rootView.statusBarTitleButton.bind(viewModel: StatusBarTitleViewModel(
            title: navigationItem.title ?? configuration.page.host.name,
            showsLogo: true,
            menu: makeStatusBarMenu(),
            backAction: nil
        ))
    }

    func makeStatusBarMenu() -> UIMenu {
        UIMenu(children: [
            UIDeferredMenuElement.uncached { [weak self] completion in
                completion(self?.presenter.makeMenuElements() ?? [])
            }
        ])
    }

    // MARK: - Actions

    @objc func onMoreTapped() {
        presenter.didTapMoreButton()
    }
}

// MARK: - SPAViewProtocol

extension SPASimplifiedViewController: SPAViewProtocol {
    var pageWebView: WKWebView { rootView.webView }

    func navigate(to url: URL) {
        rootView.webView.load(URLRequest(url: url))
    }

    func navigate(to page: ProductPage) {
        guard let currentURL = rootView.webView.url else {
            return
        }

        let target = page.applied(to: currentURL)
        guard target != currentURL else {
            return
        }

        navigate(to: target)
    }

    func updateTitle(_ title: String) {
        navigationItem.title = title
        refreshStatusStrip()
    }

    func showChainStatus(_ rows: [ChainConnectionStatusViewModel]) {
        chainStatusHost.rootView = ChainConnectionStatusBarView(models: rows)
        rootView.setChainStatusWidth(ChainConnectionStatusBarView.ringsWidth(count: rows.count))
    }

    func reload() {
        rootView.webView.reload()
    }

    func showLoading() {
        rootView.activityIndicatorView.startAnimating()
        loadIndicator.start()

        pendingFailureTask?.cancel()
        pendingFailureTask = nil
        loadingStartedAt = .now

        guard loadFailure != nil else { return }

        loadFailure = nil
        setNeedsUpdateContentUnavailableConfiguration()
    }

    func hideLoading() {
        rootView.activityIndicatorView.stopAnimating()
        loadIndicator.finish()
    }

    /// A failure arriving right after a retry would swap the error state out and back in the same
    /// beat, so the loading state is held for a minimum time before the error replaces it.
    func showLoadFailure(_ content: ErrorContent) {
        let elapsed = Date.now.timeIntervalSince(loadingStartedAt ?? .distantPast)

        pendingFailureTask = Task { [weak self] in
            try? await Task.sleep(for: .seconds(max(0, Constants.minimumLoadingDuration - elapsed)))

            guard !Task.isCancelled else { return }

            self?.display(loadFailure: content)
        }
    }

    func updateLoadPhase(_ phase: ProductLoadPhase) {
        loadIndicator.update(phase)
    }
}

// MARK: - RootScreen

extension SPASimplifiedViewController: RootScreen {}
