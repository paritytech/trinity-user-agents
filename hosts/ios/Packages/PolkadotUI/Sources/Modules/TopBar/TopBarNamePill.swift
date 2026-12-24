import DesignSystem
import UIKit

internal import SnapKit

/// The name of what is on screen. A tap opens its menu, or goes back when there is no menu.
final class TopBarNamePill: TopBarButton {
    private let nameLabel: Label = {
        let label = Label()
        label.typography = .titleMedium
        label.textColor = .fgPrimary
        label.lineBreakMode = .byTruncatingTail
        return label
    }()

    private let logoView = UIView()
    private let contentStackView = UIStackView()

    /// The menu opens from this view. Opened from the pill itself, it would cover the pill and lift a copy of it.
    private let menuAnchorView: UIView = {
        let view = UIView()
        view.isUserInteractionEnabled = false
        return view
    }()

    private var contentLeading: Constraint?
    private var outgoingContentView: UIView?
    private var backAction: (() -> Void)?

    init(logo: UIImage) {
        super.init(frame: .zero)
        setupLogo(logo)
        setupContent()
        setupMenuAnchor()
        setupLargeContentViewer()
        addAction(UIAction { [weak self] _ in self?.backAction?() }, for: .touchUpInside)
    }

    @available(*, unavailable)
    required init?(coder _: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func bind(_ item: TopBarItem, fadeDuration: TimeInterval) {
        menu = item.menu
        showsMenuAsPrimaryAction = item.menu != nil
        backAction = item.menu == nil ? item.backAction : nil
        isActionable = item.menu != nil || item.backAction != nil

        accessibilityLabel = item.title
        accessibilityTraits = isActionable ? .button : .staticText
        largeContentTitle = item.title

        guard nameLabel.text != item.title || logoView.isHidden == item.showsLogo else {
            return
        }
        guard window != nil, !isHidden else {
            showContent(of: item)
            return
        }
        fadeContent(to: item, duration: fadeDuration)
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
        static let logoLeadingInset = DSSpacings.tiny
        static let logoCircleSize: CGFloat = 32
        static let logoGlyphSize: CGFloat = 22
        static let logoSpacing = DSSpacings.small
        static let logoCircleOpacity: CGFloat = 0.1
    }

    func setupLogo(_ logo: UIImage) {
        logoView.isHidden = true
        logoView.backgroundColor = .fgPrimary.withAlphaComponent(Constants.logoCircleOpacity)
        logoView.layer.cornerRadius = Constants.logoCircleSize / 2
        logoView.snp.makeConstraints { make in
            make.size.equalTo(Constants.logoCircleSize)
        }

        let glyphView = UIImageView(image: logo.withRenderingMode(.alwaysTemplate))
        glyphView.tintColor = .fgPrimary
        glyphView.contentMode = .scaleAspectFit
        logoView.addSubview(glyphView)
        glyphView.snp.makeConstraints { make in
            make.center.equalToSuperview()
            make.size.equalTo(Constants.logoGlyphSize)
        }
    }

    func setupContent() {
        contentStackView.addArrangedSubview(logoView)
        contentStackView.addArrangedSubview(nameLabel)
        contentStackView.alignment = .center
        contentStackView.spacing = Constants.logoSpacing
        contentStackView.isUserInteractionEnabled = false

        addSubview(contentStackView)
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

    func setupLargeContentViewer() {
        showsLargeContentViewer = true
        addInteraction(UILargeContentViewerInteraction())
    }

    func makeMenuAnchorPreview() -> UITargetedPreview {
        let parameters = UIPreviewParameters()
        parameters.backgroundColor = .clear
        return UITargetedPreview(view: menuAnchorView, parameters: parameters)
    }

    func showContent(of item: TopBarItem) {
        nameLabel.text = item.title
        logoView.isHidden = !item.showsLogo
        contentLeading?.update(offset: item.showsLogo ? Constants.logoLeadingInset : Constants.horizontalPadding)
    }

    /// The new content takes its final place at once and fades in over a picture of the old one, so the text never
    /// stretches while the glass follows its width.
    func fadeContent(to item: TopBarItem, duration: TimeInterval) {
        outgoingContentView?.removeFromSuperview()
        let outgoing = contentStackView.snapshotView(afterScreenUpdates: false)
        outgoingContentView = outgoing
        if let outgoing {
            outgoing.frame = contentStackView.frame
            outgoing.isUserInteractionEnabled = false
            addSubview(outgoing)
        }

        showContent(of: item)
        glassView.animateResize(over: duration) {
            superview?.layoutIfNeeded()
        }

        contentStackView.alpha = 0
        UIView.animate(withDuration: duration, delay: 0, options: .allowUserInteraction) {
            self.contentStackView.alpha = 1
            outgoing?.alpha = 0
        } completion: { _ in
            outgoing?.removeFromSuperview()
        }
    }
}
