import UIKit
import DesignSystem
import FoundationExt
import PolkadotUI
import SnapKit

final class StatusBarTitleButton: UIButton {
    private let logoView: UIImageView = .create {
        $0.image = UIImage(resource: .polkadotLogoLoading).withRenderingMode(.alwaysTemplate)
        $0.tintColor = .monochrome(.fgPrimary)
        $0.contentMode = .scaleAspectFit
    }

    private let nameLabel: Label = .create {
        $0.typography = .titleSmall
        $0.textColor = .monochrome(.fgPrimary)
    }

    private let stackNameLabel: Label = .create {
        $0.typography = .titleSmall
        $0.textColor = .monochrome(.fgSecondary)
    }

    private let menuAnchorView: UIView = .create {
        $0.backgroundColor = .clear
        $0.isUserInteractionEnabled = false
    }

    private let contentStackView: UIStackView

    private let stackName: String?

    private var backAction: (() -> Void)?

    private var isMenuVisible = false {
        didSet { updateContentAlpha() }
    }

    override var isHighlighted: Bool {
        didSet { updateContentAlpha() }
    }

    /// `stackName` is the imported stack the app runs, shown after every title.
    init(stackName: String?) {
        self.stackName = stackName
        contentStackView = UIStackView(arrangedSubviews: [logoView, nameLabel, stackNameLabel])
        super.init(frame: .zero)
        setupLayout()
        addAction(UIAction { [weak self] _ in self?.backAction?() }, for: .touchUpInside)
    }

    @available(*, unavailable)
    required init?(coder _: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func bind(viewModel: StatusBarTitleViewModel) {
        showTitle(viewModel.title)
        // Isolated, so a right-to-left name does not move the dot to its other side.
        stackNameLabel.text = stackName.map { viewModel.title.isEmpty ? $0 : "· \u{2068}\($0)\u{2069}" }
        logoView.isHidden = !viewModel.showsLogo
        menu = viewModel.menu
        showsMenuAsPrimaryAction = viewModel.menu != nil
        backAction = viewModel.backAction
        isUserInteractionEnabled = viewModel.menu != nil || viewModel.backAction != nil
        accessibilityLabel = [viewModel.title.nilIfEmpty, stackName].compactMap(\.self).joined(separator: ", ")
        accessibilityHint = viewModel.backAction == nil ? nil : String(localized: .walletMainBackToPocket)
        accessibilityTraits = isUserInteractionEnabled ? .button : .staticText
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
        isMenuVisible = true
    }

    override func contextMenuInteraction(
        _ interaction: UIContextMenuInteraction,
        willEndFor configuration: UIContextMenuConfiguration,
        animator: (any UIContextMenuInteractionAnimating)?
    ) {
        super.contextMenuInteraction(interaction, willEndFor: configuration, animator: animator)
        isMenuVisible = false
    }
}

private extension StatusBarTitleButton {
    enum Constants {
        static let logoSize: CGFloat = 16
        static let logoSpacing = DSSpacings.smallIncreased
        static let stackNameSpacing = DSSpacings.tiny
        static let stackNameMinWidth: CGFloat = 120
        static let pressedAlpha: CGFloat = 0.5
        static let titleFadeDuration: TimeInterval = 0.25
    }

    func showTitle(_ title: String) {
        guard let previousTitle = nameLabel.text, previousTitle != title else {
            nameLabel.text = title
            return
        }

        // The whole row, since a title of another width moves the stack's name.
        UIView.transition(
            with: contentStackView,
            duration: Constants.titleFadeDuration,
            options: .transitionCrossDissolve
        ) {
            self.nameLabel.text = title
        }
    }

    func setupLayout() {
        logoView.snp.makeConstraints { make in
            make.size.equalTo(Constants.logoSize)
        }

        stackNameLabel.isHidden = stackName == nil
        // A product picks its title and the stack's publisher picks the name, so neither may push the other out.
        // A short name takes its own width and a long one the room the title leaves, at least `stackNameMinWidth`.
        stackNameLabel.setContentHuggingPriority(.required, for: .horizontal)
        stackNameLabel.setContentCompressionResistancePriority(.defaultHigh - 1, for: .horizontal)
        stackNameLabel.snp.makeConstraints { make in
            make.width.greaterThanOrEqualTo(Constants.stackNameMinWidth).priority(UILayoutPriority.defaultHigh + 1)
        }

        contentStackView.axis = .horizontal
        contentStackView.alignment = .center
        contentStackView.spacing = Constants.logoSpacing
        contentStackView.setCustomSpacing(Constants.stackNameSpacing, after: nameLabel)
        contentStackView.isUserInteractionEnabled = false

        addSubview(contentStackView)
        contentStackView.snp.makeConstraints { make in
            make.edges.equalToSuperview()
        }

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

    func updateContentAlpha() {
        contentStackView.alpha = isHighlighted || isMenuVisible ? Constants.pressedAlpha : 1
    }
}
