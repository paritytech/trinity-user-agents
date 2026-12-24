import UIKit

internal import SnapKit

/// The way back from the screen: a chevron on a glass circle.
final class TopBarBackButton: TopBarButton {
    private var action: (() -> Void)?

    override init(frame: CGRect) {
        super.init(frame: frame)
        setupGlyph()
        largeContentImage = Self.glyph
        addAction(UIAction { [weak self] _ in self?.action?() }, for: .touchUpInside)
    }

    @available(*, unavailable)
    required init?(coder _: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func bind(_ back: TopBarItem.Back) {
        action = back.action
        accessibilityLabel = back.accessibilityLabel
        largeContentTitle = back.accessibilityLabel
    }
}

private extension TopBarBackButton {
    static let glyphSize: CGFloat = 24
    static let glyph = UIImage(resource: .iconChevronRight).withHorizontallyFlippedOrientation()

    func setupGlyph() {
        snp.makeConstraints { make in
            make.width.equalTo(Self.height)
        }

        let glyphView = UIImageView(image: Self.glyph)
        glyphView.tintColor = .fgPrimary
        glyphView.contentMode = .scaleAspectFit
        addSubview(glyphView)
        glyphView.snp.makeConstraints { make in
            make.center.equalToSuperview()
            make.size.equalTo(Self.glyphSize)
        }
    }
}
