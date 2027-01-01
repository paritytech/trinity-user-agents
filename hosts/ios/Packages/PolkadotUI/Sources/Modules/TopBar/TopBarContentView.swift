import DesignSystem
import UIKit

internal import SnapKit

/// The controls of one `TopBarItem`: Back or Close, the name, and the item's buttons at the trailing end.
final class TopBarContentView: UIView {
    private let backButton = TopBarCircleButton(glyphSize: Constants.backGlyphSize)
    private let namePill: TopBarNamePill
    private var itemButtons: [TopBarCircleButton] = []
    private var namePillLeading: Constraint?
    private var namePillTrailing: Constraint?
    private var showsBack = false
    private var showsName = false

    init(logo: UIImage) {
        namePill = TopBarNamePill(logo: logo)
        super.init(frame: .zero)
        setupLayout()
        settle()
    }

    @available(*, unavailable)
    required init?(coder _: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    /// Shows `item`. What changed fades and moves over `fadeDuration`, or changes at once when it is zero.
    func bind(_ item: TopBarItem, fadeDuration: TimeInterval) {
        let duration = window == nil ? 0 : fadeDuration
        let previousPillX = (namePill.layer.presentation() ?? namePill.layer).frame.minX
        let changesBack = showsBack != (item.back != nil)
        let changesName = showsName == item.title.isEmpty

        if let back = item.back {
            backButton.bind(TopBarItem.Button(
                image: back.style == .close ? Self.closeGlyph : Self.backGlyph,
                accessibilityLabel: back.accessibilityLabel,
                action: back.action
            ), fadeDuration: showsBack ? duration : 0)
        }
        if changesBack {
            showsBack.toggle()
            namePillLeading?.update(offset: showsBack ? Constants.pillLeadingAfterBack : Constants.sideMargin)
        }
        showsName = !item.title.isEmpty

        bindButtons(item.buttons, fadeDuration: duration)
        bindName(of: item, fadeDuration: namePill.isHidden ? 0 : duration)

        guard changesBack || changesName else {
            return
        }
        guard duration > 0 else {
            settle()
            return
        }
        animateControls(movingPillFrom: changesBack ? previousPillX : nil, duration: duration)
    }
}

// MARK: - Layout

private extension TopBarContentView {
    enum Constants {
        static let sideMargin = DSSpacings.smallIncreased
        static let spacing = DSSpacings.small
        static let backGlyphSize: CGFloat = 24
        static let buttonGlyphSize: CGFloat = 18
        /// How far the name moves over to make room for Back.
        static let backReach = TopBarButton.height + spacing
        static let pillLeadingAfterBack = sideMargin + backReach
        /// How far a name that appears slides in. Shorter than `backReach`, so it does not cover Back.
        static let nameReach: CGFloat = 16
    }

    static let backGlyph = UIImage(resource: .iconChevronRight).withHorizontallyFlippedOrientation()
    static let closeGlyph = UIImage(resource: .buttonClose)

    func setupLayout() {
        addSubview(backButton)
        backButton.snp.makeConstraints { make in
            make.leading.equalToSuperview().offset(Constants.sideMargin)
            make.centerY.equalToSuperview()
        }

        addSubview(namePill)
        namePill.snp.makeConstraints { make in
            namePillLeading = make.leading.equalToSuperview().offset(Constants.sideMargin).constraint
            make.centerY.equalToSuperview()
        }
        pinNamePillTrailing()
    }

    /// The name ends before the first button, or before the end of the view when there is none.
    func pinNamePillTrailing() {
        namePillTrailing?.deactivate()
        namePill.snp.makeConstraints { make in
            let limit = itemButtons.first?.snp.leading ?? snp.trailing
            namePillTrailing = make.trailing.lessThanOrEqualTo(limit).offset(-Constants.spacing).constraint
        }
    }

    func addButton(before nextButton: UIView?) -> TopBarCircleButton {
        let button = TopBarCircleButton(glyphSize: Constants.buttonGlyphSize)
        addSubview(button)
        button.snp.makeConstraints { make in
            make.trailing.equalTo(nextButton?.snp.leading ?? snp.trailing).offset(-Constants.spacing)
            make.centerY.equalToSuperview()
        }
        return button
    }
}

// MARK: - Changes

private extension TopBarContentView {
    func bindName(of item: TopBarItem, fadeDuration: TimeInterval) {
        // A name that goes keeps its text while it fades out.
        if showsName {
            namePill.bind(item, fadeDuration: fadeDuration)
        }
        guard fadeDuration > 0 else {
            return
        }
        namePill.glassView.animateResize(over: fadeDuration) {
            layoutIfNeeded()
        }
    }

    /// Buttons that stay take their new content in place. When their number changes, the new set fades in over the
    /// old one.
    func bindButtons(_ buttons: [TopBarItem.Button], fadeDuration: TimeInterval) {
        guard buttons.count == itemButtons.count else {
            replaceButtons(with: buttons, fadeDuration: fadeDuration)
            return
        }
        zip(itemButtons, buttons).forEach { $0.bind($1) }
    }

    func replaceButtons(with buttons: [TopBarItem.Button], fadeDuration: TimeInterval) {
        let outgoing = itemButtons
        var incoming: [TopBarCircleButton] = []
        for button in buttons.reversed() {
            let view = addButton(before: incoming.first)
            view.bind(button)
            incoming.insert(view, at: 0)
        }
        itemButtons = incoming
        pinNamePillTrailing()

        guard fadeDuration > 0 else {
            outgoing.forEach { $0.removeFromSuperview() }
            return
        }
        outgoing.forEach { $0.isUserInteractionEnabled = false }
        incoming.forEach { $0.alpha = 0 }
        UIView.animate(withDuration: fadeDuration, delay: 0, options: .allowUserInteraction) {
            outgoing.forEach { $0.alpha = 0 }
            incoming.forEach { $0.alpha = 1 }
        } completion: { _ in
            outgoing.forEach { $0.removeFromSuperview() }
        }
    }

    func settle() {
        namePill.transform = .identity
        backButton.transform = .identity
        fadeControls()
        hideFadedControls()
    }

    /// Back slides and fades while the name slides beside it. The name is laid out in its final place and moves by a
    /// transform, so its glass follows only the width. A name that appears slides in from the left. With Reduce Motion
    /// both fade in place.
    ///
    /// `previousPillX` is nil when the name keeps its place.
    func animateControls(movingPillFrom previousPillX: CGFloat?, duration: TimeInterval) {
        let slides = !UIAccessibility.isReduceMotionEnabled
        let awayTransform = slides ? CGAffineTransform(translationX: -Constants.backReach, y: 0) : .identity

        UIView.performWithoutAnimation {
            layoutIfNeeded()
            if let previousPillX, !namePill.isHidden {
                placePillAtStart(previousPillX: previousPillX, slides: slides)
            }
            if showsName, namePill.isHidden {
                namePill.isHidden = false
                namePill.alpha = 0
                namePill.transform = slides ? CGAffineTransform(translationX: -Constants.nameReach, y: 0) : .identity
            }
            if showsBack, backButton.isHidden {
                backButton.isHidden = false
                backButton.alpha = 0
                backButton.transform = awayTransform
            }
        }

        UIView.animate(withDuration: duration, delay: 0, options: .allowUserInteraction) { [self] in
            namePill.transform = .identity
            backButton.transform = showsBack ? .identity : awayTransform
            fadeControls()
        } completion: { [self] _ in
            hideFadedControls()
        }
    }

    func placePillAtStart(previousPillX: CGFloat, slides: Bool) {
        namePill.layer.removeAllAnimations()
        namePill.transform = .identity
        if slides {
            namePill.transform = CGAffineTransform(translationX: previousPillX - namePill.frame.minX, y: 0)
        } else {
            namePill.alpha = 0
        }
    }

    func fadeControls() {
        namePill.alpha = showsName ? 1 : 0
        backButton.alpha = showsBack ? 1 : 0
    }

    func hideFadedControls() {
        namePill.isHidden = !showsName
        backButton.isHidden = !showsBack
    }
}
