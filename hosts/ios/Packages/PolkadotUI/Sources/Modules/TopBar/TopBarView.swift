import DesignSystem
import UIKit
import UIKitExt
import WebKit

internal import SnapKit

/// A screen, such as a camera, over which the theme's colour must not show behind the system status bar.
public protocol TopBarThemeWashHiding: AnyObject {}

/// The app's bar, from the top edge of the screen to the content below it. It is clear, so the content shows between
/// its controls. Only the system status bar has a tint behind it: the top scroll edge effect of the bound scroll view
/// on iOS 26 and later, or a wash before that.
public final class TopBarView: UIView {
    /// What the bar adds to the top safe area of the content below it.
    public static let safeAreaHeight = TopBarControlsView.height + contentGap
    public static let titleFadeDuration: TimeInterval = 0.324

    /// The space under the controls.
    private static let contentGap = DSSpacings.small
    /// How far the tint reaches into the bar.
    private static let tintReach: CGFloat = 20

    private let controls: TopBarControlsView
    private let tintsStatusBar: Bool
    /// The edge effect grows to cover all that is in the view of its interaction, so the controls stay out of this one.
    private let statusBarTint = UIView()
    private var scrollEdgeInteraction: UIInteraction?
    private let themeWash = TopBarThemeWashView()
    private var pageSampler: TopBarPageSampler?
    private var pageColor: UIColor?

    /// The system status bar's style over a page that is dark in a light theme, or light in a dark one. Nil leaves it
    /// to the screen, as it always is from iOS 26, where the edge effect sets it.
    public private(set) var pageStatusBarStyle: UIStatusBarStyle? {
        didSet {
            guard pageStatusBarStyle != oldValue else { return }
            onStatusBarStyleChange?()
        }
    }

    public var onStatusBarStyleChange: (() -> Void)?

    /// The view at the trailing end. It keeps its own width, and the name shrinks to make room for it.
    public var accessoryView: UIView? {
        get { controls.accessoryView }
        set { controls.accessoryView = newValue }
    }

    /// `logo` is drawn as a template beside the title of an item that shows it. Pass false for `tintsStatusBar` where
    /// the bar is not under the system status bar, as in a page sheet.
    public init(logo: UIImage, tintsStatusBar: Bool = true) {
        controls = TopBarControlsView(logo: logo)
        self.tintsStatusBar = tintsStatusBar
        super.init(frame: .zero)

        if tintsStatusBar {
            setupStatusBarTint()
        }

        addSubview(controls)
        controls.snp.makeConstraints { make in
            make.leading.trailing.equalTo(safeAreaLayoutGuide)
            make.bottom.equalToSuperview().inset(Self.contentGap)
        }
    }

    @available(*, unavailable)
    required init?(coder _: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    /// Shows `item`. What changed fades and moves over `fadeDuration`, or changes at once when it is zero. Does
    /// nothing while a crossfade runs, so bind again when it ends.
    public func bind(_ item: TopBarItem, fadeDuration: TimeInterval = TopBarView.titleFadeDuration) {
        controls.bind(item, fadeDuration: fadeDuration)
    }

    /// A touch outside the bar's controls reaches the screen below.
    override public func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
        let hitView = super.hitTest(point, with: event)
        return hitView === self ? nil : hitView
    }

    public func bindScrollEdge(toContentOf controller: UIViewController?) {
        let content = (controller as? UINavigationController)?.topViewController ?? controller
        bindScrollEdge(to: content?.contentScrollView(for: .top))
        themeWash.isHidden = !Self.needsThemeWash || content is TopBarThemeWashHiding
    }

    public func bindScrollEdge(to scrollView: UIScrollView?) {
        guard tintsStatusBar else { return }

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

// MARK: - Crossfade

/// A change of content that an animation of the caller drives, such as one that follows a finger. The accessory stays
/// as it is.
public extension TopBarView {
    /// Lays out `item` over the current content, still unseen.
    func beginCrossfade(to item: TopBarItem) {
        controls.beginCrossfade(to: item)
    }

    /// Shows the incoming content in place of the current one. Call it inside the animation. Does nothing without a
    /// crossfade.
    func showCrossfadeTarget() {
        controls.showCrossfadeTarget()
    }

    /// Keeps the incoming content, or the one it was to replace when cancelled.
    func endCrossfade(isCancelled: Bool) {
        controls.endCrossfade(isCancelled: isCancelled)
    }
}

private extension TopBarView {
    func setupStatusBarTint() {
        statusBarTint.isUserInteractionEnabled = false
        addSubview(statusBarTint)
        statusBarTint.snp.makeConstraints { make in
            make.leading.trailing.top.equalToSuperview()
            make.bottom.equalToSuperview().inset(Self.safeAreaHeight - Self.tintReach)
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
    }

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
