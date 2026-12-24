import DesignSystem
import UIKit

/// A fade from the host background at the top of the screen to clear just below the Top bar.
final class TopBarThemeWashView: UIView {
    static let overhang: CGFloat = 16

    private static let topAlpha: CGFloat = 0.7

    override static var layerClass: AnyClass { CAGradientLayer.self }

    override init(frame: CGRect) {
        super.init(frame: frame)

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

private extension TopBarThemeWashView {
    func applyThemeColors() {
        let background = UIColor.bgSurfaceMain.resolvedColor(with: traitCollection)
        (layer as? CAGradientLayer)?.colors = [
            background.withAlphaComponent(Self.topAlpha).cgColor,
            background.withAlphaComponent(0).cgColor
        ]
    }
}
