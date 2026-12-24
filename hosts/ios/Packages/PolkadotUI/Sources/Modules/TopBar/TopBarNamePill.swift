import DesignSystem
import UIKit

internal import SnapKit

/// The name of what is on screen. A tap opens its menu. Without a menu it is plain text on glass.
final class TopBarNamePill: TopBarButton {
    private let nameLabel: Label = {
        let label = Label()
        label.typography = .titleMedium
        label.textColor = .monochrome(.fgPrimary)
        label.lineBreakMode = .byTruncatingTail
        return label
    }()

    private let logoView = UIView()
    private let avatarView = DSAvatarView(size: .s32)
    private let contentStackView = UIStackView()

    /// The menu opens from this view. Opened from the pill itself, it would cover the pill and lift a copy of it.
    private let menuAnchorView: UIView = {
        let view = UIView()
        view.isUserInteractionEnabled = false
        return view
    }()

    private var contentLeading: Constraint?
    private var outgoingContentView: UIView?
    private var shownImage: TopBarItem.Image?

    init(logo: UIImage) {
        super.init(frame: .zero)
        setupLogo(logo)
        setupContent()
        setupMenuAnchor()
    }

    @available(*, unavailable)
    required init?(coder _: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    /// Shows `item`. A new title fades over `fadeDuration`, and the image fades with it when it changes too. The layout
    /// is left to the caller.
    func bind(_ item: TopBarItem, fadeDuration: TimeInterval) {
        menu = item.menu
        showsMenuAsPrimaryAction = item.menu != nil
        isActionable = item.menu != nil

        accessibilityLabel = item.title
        accessibilityTraits = isActionable ? .button : .staticText
        largeContentTitle = item.title

        // Under the same title a loaded avatar takes its place on its own, so the pill does not flash.
        guard fadeDuration > 0, nameLabel.text != item.title else {
            showContent(of: item)
            return
        }
        fade(shownImage == item.image ? nameLabel : contentStackView, to: item, duration: fadeDuration)
    }

    override func contextMenuInteraction(
        _: UIContextMenuInteraction,
        configuration _: UIContextMenuConfiguration,
        highlightPreviewForItemWithIdentifier _: any NSCopying
    ) -> UITargetedPreview? {
        makeMenuAnchorPreview()
    }

    override func contextMenuInteraction(
        _: UIContextMenuInteraction,
        configuration _: UIContextMenuConfiguration,
        dismissalPreviewForItemWithIdentifier _: any NSCopying
    ) -> UITargetedPreview? {
        makeMenuAnchorPreview()
    }

    override func contextMenuInteraction(
        _ interaction: UIContextMenuInteraction,
        willDisplayMenuFor configuration: UIContextMenuConfiguration,
        animator: (any UIContextMenuInteractionAnimating)?
    ) {
        super.contextMenuInteraction(interaction, willDisplayMenuFor: configuration, animator: animator)
        glassView.isLit = true
    }

    override func contextMenuInteraction(
        _ interaction: UIContextMenuInteraction,
        willEndFor configuration: UIContextMenuConfiguration,
        animator: (any UIContextMenuInteractionAnimating)?
    ) {
        super.contextMenuInteraction(interaction, willEndFor: configuration, animator: animator)
        glassView.isLit = false
    }
}

private extension TopBarNamePill {
    enum Constants {
        static let horizontalPadding = DSSpacings.mediumIncreased
        static let imageLeadingInset = DSSpacings.tiny
        static let imageSpacing = DSSpacings.small
        static let logoGlyphSize: CGFloat = 22
        static let logoCircleOpacity: CGFloat = 0.1
    }

    func setupLogo(_ logo: UIImage) {
        logoView.backgroundColor = .monochrome(.fgPrimary).withAlphaComponent(Constants.logoCircleOpacity)
        logoView.layer.cornerRadius = avatarView.proposedDimension / 2

        let glyphView = UIImageView(image: logo.withRenderingMode(.alwaysTemplate))
        glyphView.tintColor = .monochrome(.fgPrimary)
        glyphView.contentMode = .scaleAspectFit
        logoView.addSubview(glyphView)
        glyphView.snp.makeConstraints { make in
            make.center.equalToSuperview()
            make.size.equalTo(Constants.logoGlyphSize)
        }
    }

    func setupContent() {
        [logoView, avatarView, nameLabel].forEach(contentStackView.addArrangedSubview)
        [logoView, avatarView].forEach { imageView in
            imageView.isHidden = true
            imageView.snp.makeConstraints { make in
                // Not required, because the stack view squeezes a hidden view to no width.
                make.size.equalTo(avatarView.proposedDimension).priority(999)
            }
        }
        contentStackView.alignment = .center
        contentStackView.spacing = Constants.imageSpacing
        contentStackView.isUserInteractionEnabled = false

        glassView.contentView.addSubview(contentStackView)
        contentStackView.snp.makeConstraints { make in
            contentLeading = make.leading.equalToSuperview().offset(Constants.horizontalPadding).constraint
            make.trailing.equalToSuperview().offset(-Constants.horizontalPadding)
            make.centerY.equalToSuperview()
        }
    }

    func setupMenuAnchor() {
        addSubview(menuAnchorView)
        menuAnchorView.snp.makeConstraints { make in
            make.leading.trailing.equalToSuperview()
            make.top.equalTo(snp.bottom)
            make.height.equalTo(1)
        }
    }

    func makeMenuAnchorPreview() -> UITargetedPreview {
        let parameters = UIPreviewParameters()
        parameters.backgroundColor = .clear
        return UITargetedPreview(view: menuAnchorView, parameters: parameters)
    }

    func showContent(of item: TopBarItem) {
        nameLabel.text = item.title

        guard shownImage != item.image else {
            return
        }
        shownImage = item.image
        contentLeading?.update(offset: item.image == nil ? Constants.horizontalPadding : Constants.imageLeadingInset)

        logoView.isHidden = item.image != .logo
        guard case let .avatar(placeholder, icon) = item.image else {
            avatarView.isHidden = true
            return
        }
        avatarView.isHidden = false
        avatarView.viewModel = placeholder
        avatarView.icon = icon
    }

    /// The new content takes its final place at once and fades in over a picture of the old one, so the text never
    /// stretches while the glass follows its width.
    func fade(_ changingView: UIView, to item: TopBarItem, duration: TimeInterval) {
        outgoingContentView?.removeFromSuperview()
        let outgoing = changingView.snapshotView(afterScreenUpdates: false)
        outgoingContentView = outgoing
        if let outgoing {
            outgoing.frame = changingView.convert(changingView.bounds, to: glassView.contentView)
            outgoing.isUserInteractionEnabled = false
            glassView.contentView.addSubview(outgoing)
        }

        showContent(of: item)

        changingView.alpha = 0
        UIView.animate(withDuration: duration, delay: 0, options: .allowUserInteraction) {
            changingView.alpha = 1
            outgoing?.alpha = 0
        } completion: { _ in
            outgoing?.removeFromSuperview()
        }
    }
}
