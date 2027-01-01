import ExternalAccessibility
import UIKit

internal import SnapKit

/// A glyph on a glass circle: Back, or a button of the item.
final class TopBarCircleButton: TopBarButton {
    private let glyphView = UIImageView()
    private var action: (() -> Void)?

    init(glyphSize: CGFloat) {
        super.init(frame: .zero)
        setupGlyph(size: glyphSize)
        addAction(UIAction { [weak self] _ in self?.action?() }, for: .touchUpInside)
    }

    @available(*, unavailable)
    required init?(coder _: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func bind(_ button: TopBarItem.Button) {
        action = button.action
        glyphView.image = button.image.withRenderingMode(.alwaysTemplate)
        accessibilityLabel = button.accessibilityLabel
        accessibilityId(button.accessibilityId)
        largeContentTitle = button.accessibilityLabel
        largeContentImage = button.image
    }
}

private extension TopBarCircleButton {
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
}
