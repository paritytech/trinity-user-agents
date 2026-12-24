import SnapKit
import UIKit
import WebKit

/// Holds the Top bar and draws under it the top scroll edge effect of the bound scroll view on iOS 26 and
/// later, or a wash in the host theme where the system effect does not follow the theme.
final class TopBarBackingView: UIView {
    /// The part of the bar that takes the light or dark style of the page under it. The rest is on glass, which has a
    /// fill in the host theme.
    private let pageStyledView: UIView

    private var scrollEdgeInteraction: UIInteraction?
    private let themeWash = TopBarThemeWashView()
    private var pageSampler: TopBarPageSampler?

    init(pageStyledView: UIView) {
        self.pageStyledView = pageStyledView
        super.init(frame: .zero)

        addSubview(themeWash)
        themeWash.snp.makeConstraints { make in
            make.leading.trailing.top.equalToSuperview()
            make.bottom.equalToSuperview().offset(TopBarThemeWashView.overhang)
        }
        themeWash.isHidden = !Self.needsThemeWash

        if #available(iOS 26.0, *) {
            let interaction = UIScrollEdgeElementContainerInteraction()
            interaction.edge = .top
            addInteraction(interaction)
            scrollEdgeInteraction = interaction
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
        guard
            #available(iOS 26.0, *),
            let interaction = scrollEdgeInteraction as? UIScrollEdgeElementContainerInteraction
        else {
            return
        }

        followPageColor(of: scrollView?.superview as? WKWebView)

        if scrollView === interaction.scrollView {
            return
        }
        scrollView?.topEdgeEffect.style = .soft
        interaction.scrollView = scrollView
    }
}

private extension TopBarBackingView {
    /// The gap between the two keeps a page whose colour sits near the middle from flipping the rings back and forth.
    static let darkPageLuminance: CGFloat = 0.4
    static let lightPageLuminance: CGFloat = 0.6

    /// Follows the colour of the page under the bar. The web view takes it as its background, which iOS 27 tints the
    /// edge effect with, and the page-styled view takes its light or dark style.
    func followPageColor(of webView: WKWebView?) {
        pageSampler?.stop()
        pageSampler = nil
        guard let webView else {
            pageStyledView.overrideUserInterfaceStyle = .unspecified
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
        let currentColor = webView.backgroundColor?.resolvedColor(with: traitCollection)
        let isCurrentColor = currentColor.map { pageColor.isClose(to: $0) } ?? false
        if !isCurrentColor {
            webView.backgroundColor = pageColor
        }

        let luminance = pageColor.luminance
        if luminance < Self.darkPageLuminance {
            pageStyledView.overrideUserInterfaceStyle = .dark
        } else if luminance > Self.lightPageLuminance {
            pageStyledView.overrideUserInterfaceStyle = .light
        }
    }

    /// Before iOS 26 there is no edge effect, so the wash is all the bar has. From iOS 26 the edge effect tints
    /// the band behind the bar, and the page-styled view follows the page colour under it.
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
