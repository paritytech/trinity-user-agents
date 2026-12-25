import DesignSystem
import ExternalAccessibility
import UIKit

internal import SnapKit

/// A glyph on a glass circle: Back, Close, or a button of the item.
final class TopBarCircleButton: TopBarButton {
    private let glyphView = UIImageView()
    private let dotView = UIView()
    private var action: (() -> Void)?

    init(glyphSize: CGFloat) {
        super.init(frame: .zero)
        setupGlyph(size: glyphSize)
        setupDot()
        addAction(UIAction { [weak self] _ in self?.action?() }, for: .touchUpInside)
    }

    @available(*, unavailable)
    required init?(coder _: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    /// A new glyph fades in over `fadeDuration`, or shows at once when it is zero.
    func bind(_ button: TopBarItem.Button, fadeDuration: TimeInterval = 0) {
        action = button.action
        // The glyph view holds a template copy, so only the large content image compares with the new one.
        showGlyph(button.image, fadeDuration: button.image == largeContentImage ? 0 : fadeDuration)
        dotView.isHidden = button.dotAccessibilityValue == nil
        accessibilityLabel = button.accessibilityLabel
        accessibilityValue = button.dotAccessibilityValue
        accessibilityId(button.accessibilityId)
        largeContentTitle = button.accessibilityLabel
        largeContentImage = button.image
    }
}

private extension TopBarCircleButton {
    enum Constants {
        static let dotSize = DSSpacings.small
        static let dotOverhang: CGFloat = 3
    }

    func showGlyph(_ image: UIImage, fadeDuration: TimeInterval) {
        let glyph = image.withRenderingMode(.alwaysTemplate)
        guard fadeDuration > 0 else {
            glyphView.image = glyph
            return
        }
        UIView.transition(
            with: glyphView,
            duration: fadeDuration,
            options: [.transitionCrossDissolve, .allowUserInteraction, .beginFromCurrentState]
        ) { [glyphView] in
            glyphView.image = glyph
        }
    }

    func setupGlyph(size: CGFloat) {
        snp.makeConstraints { make in
            make.width.equalTo(Self.height)
        }

        glyphView.tintColor = .monochrome(.fgPrimary)
        glyphView.contentMode = .scaleAspectFit
        glassView.contentView.addSubview(glyphView)
        glyphView.snp.makeConstraints { make in
            make.center.equalToSuperview()
            make.size.equalTo(size)
        }
    }

    /// The dot sits on the top trailing corner of the glyph.
    func setupDot() {
        dotView.backgroundColor = .monochrome(.fgError)
        dotView.layer.cornerRadius = Constants.dotSize / 2
        glassView.contentView.addSubview(dotView)
        dotView.snp.makeConstraints { make in
            make.top.equalTo(glyphView).offset(-Constants.dotOverhang)
            make.trailing.equalTo(glyphView).offset(Constants.dotOverhang)
            make.size.equalTo(Constants.dotSize)
        }
    }
}
