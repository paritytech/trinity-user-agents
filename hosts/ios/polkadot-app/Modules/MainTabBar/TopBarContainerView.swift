import DesignSystem
import PolkadotUI
import SnapKit
import UIKit
import WebKit

/// Owns the Top bar and lays it out. It is clear, so the content shows between the bar's controls. Only the system
/// status bar has a tint behind it: the top scroll edge effect of the bound scroll view on iOS 26 and later, or a wash
/// before that.
final class TopBarContainerView: UIView {
    let topBar = TopBarView(logo: UIImage(resource: .polkadotLogoLoading))

    /// How far the tint reaches into the bar.
    private static let tintReach: CGFloat = 20

    /// The edge effect grows to cover all that is in the view of its interaction, so the bar stays out of this one.
    private let statusBarTint = UIView()
    private var scrollEdgeInteraction: UIInteraction?
    private let themeWash = TopBarThemeWashView()
    private var pageSampler: TopBarPageSampler?
    private var pageColor: UIColor?

    /// The system status bar's style over a page that is dark in a light theme, or light in a dark one. Nil leaves it
    /// to the screen, as it always is from iOS 26, where the edge effect sets it.
    private(set) var pageStatusBarStyle: UIStatusBarStyle? {
        didSet {
            guard pageStatusBarStyle != oldValue else { return }
            onStatusBarStyleChange?()
        }
    }

    var onStatusBarStyleChange: (() -> Void)?

    init() {
        super.init(frame: .zero)

        statusBarTint.isUserInteractionEnabled = false
        addSubview(statusBarTint)
        statusBarTint.snp.makeConstraints { make in
            make.leading.trailing.top.equalToSuperview()
            make.bottom.equalToSuperview().inset(TopBarView.safeAreaHeight - Self.tintReach)
        }

        statusBarTint.addSubview(themeWash)
        themeWash.snp.makeConstraints { make in
            make.leading.trailing.top.equalToSuperview()
            make.bottom.equalToSuperview().offset(TopBarThemeWashView.overhang)
        }
        themeWash.isHidden = !Self.needsThemeWash
        if Self.needsThemeWash {
            registerForTraitChanges([DSThemeTrait.self]) { (view: Self, _) in
                view.tintWash()
            }
        }

        if #available(iOS 26.0, *) {
            let interaction = UIScrollEdgeElementContainerInteraction()
            interaction.edge = .top
            statusBarTint.addInteraction(interaction)
            scrollEdgeInteraction = interaction
            addEdgeEffectShape()
        }

        addSubview(topBar)
        topBar.snp.makeConstraints { make in
            make.leading.trailing.equalTo(safeAreaLayoutGuide)
            make.bottom.equalToSuperview().inset(TopBarView.contentGap)
        }
    }

    @available(*, unavailable)
    required init?(coder _: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    /// A touch outside the bar's controls reaches the screen below.
    override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
        let hitView = super.hitTest(point, with: event)
        return hitView === self ? nil : hitView
    }

    func bindScrollEdge(toContentOf controller: UIViewController?) {
        let content = (controller as? UINavigationController)?.topViewController ?? controller
        bindScrollEdge(to: content?.contentScrollView(for: .top))
    }

    func bindScrollEdge(to scrollView: UIScrollView?) {
        followPageColor(of: scrollView?.superview as? WKWebView)

        guard
            #available(iOS 26.0, *),
            let interaction = scrollEdgeInteraction as? UIScrollEdgeElementContainerInteraction
        else {
            return
        }

        if scrollView === interaction.scrollView {
            return
        }
        scrollView?.topEdgeEffect.style = .soft
        interaction.scrollView = scrollView
    }
}

private extension TopBarContainerView {
    /// iOS 26 draws the edge effect only around labels, images and controls. iOS 27 draws it for an empty view too.
    func addEdgeEffectShape() {
        if #available(iOS 27.0, *) {
            return
        }

        let shape = UILabel()
        shape.text = " "
        shape.isAccessibilityElement = false
        statusBarTint.addSubview(shape)
        shape.snp.makeConstraints { make in
            make.edges.equalToSuperview()
        }
    }

    /// The gap between the two keeps a page whose colour sits near the middle from flipping the bar back and forth.
    static let darkPageLuminance: CGFloat = 0.4
    static let lightPageLuminance: CGFloat = 0.6

    /// Follows the colour of the page under the bar, whose light or dark style the bar's controls take.
    func followPageColor(of webView: WKWebView?) {
        pageSampler?.stop()
        pageSampler = nil
        guard let webView else {
            overrideUserInterfaceStyle = .unspecified
            pageColor = nil
            tintWash()
            return
        }

        pageSampler = TopBarPageSampler(
            webView: webView,
            applicationState: UIApplication.shared
        ) { [weak self, weak webView] color in
            guard let webView else { return }
            self?.applyPageColor(color, to: webView)
        }
    }

    func applyPageColor(_ pageColor: UIColor, to webView: WKWebView) {
        let luminance = pageColor.luminance
        if luminance < Self.darkPageLuminance {
            overrideUserInterfaceStyle = .dark
        } else if luminance > Self.lightPageLuminance {
            overrideUserInterfaceStyle = .light
        }

        if Self.needsThemeWash {
            self.pageColor = pageColor
            tintWash()
        } else {
            tintEdgeEffect(of: webView, with: pageColor)
        }
    }

    /// iOS 27 tints the edge effect with the background of the web view.
    func tintEdgeEffect(of webView: WKWebView, with pageColor: UIColor) {
        let currentColor = webView.backgroundColor?.resolvedColor(with: traitCollection)
        let isCurrentColor = currentColor.map { pageColor.isClose(to: $0) } ?? false
        if !isCurrentColor {
            webView.backgroundColor = pageColor
        }
    }

    /// The wash keeps the theme's colour over a page that is as light or dark as the theme, so what scrolls under the
    /// bar does not tint it.
    func tintWash() {
        let themeColor = UIColor.bgSurfaceMain.resolvedColor(with: traitCollection)
        let themeStyle: UIUserInterfaceStyle = themeColor.isLight ? .light : .dark
        let pageStyle = overrideUserInterfaceStyle
        guard let pageColor, pageStyle != .unspecified, pageStyle != themeStyle else {
            themeWash.pageColor = nil
            pageStatusBarStyle = nil
            return
        }

        themeWash.pageColor = pageColor
        pageStatusBarStyle = pageStyle == .dark ? .lightContent : .darkContent
    }

    /// Before iOS 26 there is no edge effect, so the wash is all the bar has. From iOS 26 the edge effect tints
    /// the band behind the bar.
    static var needsThemeWash: Bool {
        if #available(iOS 26.0, *) {
            return false
        }

        return true
    }
}

private extension UIColor {
    var luminance: CGFloat {
        let (red, green, blue) = rgb
        return 0.2126 * red + 0.7152 * green + 0.0722 * blue
    }

    func isClose(to other: UIColor) -> Bool {
        let (red, green, blue) = rgb
        let (otherRed, otherGreen, otherBlue) = other.rgb
        return max(abs(red - otherRed), abs(green - otherGreen), abs(blue - otherBlue)) < 0.05
    }

    // swiftlint:disable:next large_tuple
    private var rgb: (red: CGFloat, green: CGFloat, blue: CGFloat) {
        var red: CGFloat = 0, green: CGFloat = 0, blue: CGFloat = 0, alpha: CGFloat = 0
        getRed(&red, green: &green, blue: &blue, alpha: &alpha)
        return (red, green, blue)
    }
}
