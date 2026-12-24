import DesignSystem
import UIKit

internal import SnapKit

/// The app's bar under the system status bar: Back and the name of what is on screen at the leading end, and
/// the host's accessory at the trailing end.
public final class TopBarView: UIView {
    public static let height: CGFloat = 44
    /// Space between the bar and the content below it.
    public static let contentGap = DSSpacings.small
    /// What the bar adds to the top safe area of the content below it.
    public static let safeAreaHeight = height + contentGap
    public static let titleFadeDuration: TimeInterval = 0.324

    /// The view at the trailing end. It keeps its own width, and the name shrinks to make room for it.
    public var accessoryView: UIView? {
        didSet { replaceAccessory(oldValue) }
    }

    private let backButton = TopBarBackButton()
    private let namePill: TopBarNamePill
    private let accessorySlot = UIView()
    private var namePillLeading: Constraint?
    private var showsBack = false

    /// `logo` is drawn as a template beside the title of an item that shows it.
    public init(logo: UIImage) {
        namePill = TopBarNamePill(logo: logo)
        super.init(frame: .zero)
        namePill.isHidden = true
        backButton.isHidden = true
        setupLayout()
    }

    @available(*, unavailable)
    required init?(coder _: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    /// Shows `item`. A changed title fades and Back comes or goes over `fadeDuration`, or at once when it is zero.
    public func bind(_ item: TopBarItem, fadeDuration: TimeInterval = TopBarView.titleFadeDuration) {
        let animates = window != nil && !namePill.isHidden && fadeDuration > 0
        let previousPillX = (namePill.layer.presentation() ?? namePill.layer).frame.minX
        let changesBack = showsBack != (item.back != nil)

        if let back = item.back {
            backButton.bind(back)
        }
        if changesBack {
            showsBack.toggle()
            namePillLeading?.update(offset: showsBack ? Constants.pillLeadingAfterBack : Constants.sideMargin)
        }
        namePill.bind(item, fadeDuration: fadeDuration)
        namePill.isHidden = item.title.isEmpty

        guard changesBack else {
            return
        }
        guard animates else {
            settleBack()
            return
        }
        animateBack(movingPillFrom: previousPillX, duration: fadeDuration)
    }

    /// Only a control takes a touch. Every other touch reaches the content under the bar.
    override public func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
        let hitView = super.hitTest(point, with: event)
        var candidate = hitView
        while let view = candidate, view !== self {
            if view is UIControl {
                return hitView
            }
            candidate = view.superview
        }
        return nil
    }
}

private extension TopBarView {
    enum Constants {
        static let sideMargin = DSSpacings.smallIncreased
        static let spacing = DSSpacings.small
        /// How far the name moves over to make room for Back.
        static let backReach = TopBarButton.height + spacing
        static let pillLeadingAfterBack = sideMargin + backReach
    }

    func setupLayout() {
        snp.makeConstraints { make in
            make.height.equalTo(Self.height)
        }

        addSubview(accessorySlot)
        accessorySlot.snp.makeConstraints { make in
            make.trailing.equalToSuperview().inset(Constants.sideMargin)
            make.top.bottom.equalToSuperview()
            make.width.equalTo(0).priority(.low)
        }

        addSubview(backButton)
        backButton.snp.makeConstraints { make in
            make.leading.equalToSuperview().offset(Constants.sideMargin)
            make.centerY.equalToSuperview()
        }

        addSubview(namePill)
        namePill.snp.makeConstraints { make in
            namePillLeading = make.leading.equalToSuperview().offset(Constants.sideMargin).constraint
            make.centerY.equalToSuperview()
            make.trailing.lessThanOrEqualTo(accessorySlot.snp.leading).offset(-Constants.spacing)
        }
    }

    func settleBack() {
        backButton.isHidden = !showsBack
        backButton.alpha = showsBack ? 1 : 0
        backButton.transform = .identity
    }

    /// Back slides and fades while the name slides beside it. The name is laid out in its final place and moves by a
    /// transform, so its glass follows only the width. With Reduce Motion both fade in place.
    func animateBack(movingPillFrom previousPillX: CGFloat, duration: TimeInterval) {
        let slides = !UIAccessibility.isReduceMotionEnabled
        let awayTransform = slides ? CGAffineTransform(translationX: -Constants.backReach, y: 0) : .identity

        UIView.performWithoutAnimation {
            layoutIfNeeded()
            placePillAtStart(previousPillX: previousPillX, slides: slides)
            if showsBack, backButton.isHidden {
                backButton.isHidden = false
                backButton.alpha = 0
                backButton.transform = awayTransform
            }
        }

        UIView.animate(withDuration: duration, delay: 0, options: .allowUserInteraction) { [self] in
            namePill.transform = .identity
            namePill.alpha = 1
            backButton.alpha = showsBack ? 1 : 0
            backButton.transform = showsBack ? .identity : awayTransform
        } completion: { [self] _ in
            backButton.isHidden = !showsBack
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

    func replaceAccessory(_ previousView: UIView?) {
        previousView?.removeFromSuperview()

        guard let accessoryView else {
            return
        }
        accessoryView.setContentHuggingPriority(.defaultHigh, for: .horizontal)
        accessoryView.setContentCompressionResistancePriority(.required, for: .horizontal)
        accessorySlot.addSubview(accessoryView)
        accessoryView.snp.makeConstraints { make in
            make.leading.trailing.centerY.equalToSuperview()
        }
    }
}
