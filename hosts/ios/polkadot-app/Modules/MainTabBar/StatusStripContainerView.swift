import DesignSystem
import SnapKit
import UIKit
import WebKit

/// Holds the status strip and draws under it the top scroll edge effect of the bound scroll view on iOS 26 and
/// later, or a wash in the host theme where the system effect does not follow the theme.
final class StatusStripContainerView: UIView {
    private var scrollEdgeInteraction: UIInteraction?
    private let themeWash = StatusStripThemeWashView()

    override init(frame: CGRect) {
        super.init(frame: frame)

        addSubview(themeWash)
        themeWash.snp.makeConstraints { make in
            make.leading.trailing.top.equalToSuperview()
            make.bottom.equalToSuperview().offset(StatusStripThemeWashView.overhang)
        }
        themeWash.isHidden = !Self.needsThemeWash(over: nil)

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

    func bindScrollEdge(toContentOf controller: UIViewController?) {
        let content = (controller as? UINavigationController)?.topViewController ?? controller
        bindScrollEdge(to: content?.contentScrollView(for: .top))
    }

    func bindScrollEdge(to scrollView: UIScrollView?) {
        themeWash.isHidden = !Self.needsThemeWash(over: scrollView)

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

private extension StatusStripContainerView {
    /// Before iOS 26 there is no edge effect, so the wash is all the strip has. iOS 26 tints the soft edge effect
    /// from the content under it, so over a product page, which can have any background, the strip would take the
    /// page's colours. iOS 27 tints it from the host theme by itself.
    static func needsThemeWash(over scrollView: UIScrollView?) -> Bool {
        if #available(iOS 27.0, *) {
            return false
        }
        if #available(iOS 26.0, *) {
            return scrollView?.superview is WKWebView
        }

        return true
    }
}

/// A fade from the host background at the top of the screen to clear just below the strip.
private final class StatusStripThemeWashView: UIView {
    static let overhang: CGFloat = 16

    private static let topAlpha: CGFloat = 0.7

    override static var layerClass: AnyClass { CAGradientLayer.self }

    override init(frame: CGRect) {
        super.init(frame: frame)

        isHidden = true
        isUserInteractionEnabled = false
        applyThemeColors()
        registerForTraitChanges([DSThemeTrait.self, UITraitUserInterfaceStyle.self]) { (view: Self, _) in
            view.applyThemeColors()
        }
    }

    @available(*, unavailable)
    required init?(coder _: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }
}

private extension StatusStripThemeWashView {
    func applyThemeColors() {
        let background = UIColor.bgSurfaceMain.resolvedColor(with: traitCollection)
        (layer as? CAGradientLayer)?.colors = [
            background.withAlphaComponent(Self.topAlpha).cgColor,
            background.withAlphaComponent(0).cgColor
        ]
    }
}
