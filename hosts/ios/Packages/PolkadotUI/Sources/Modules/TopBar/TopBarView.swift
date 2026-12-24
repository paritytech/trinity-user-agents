import DesignSystem
import UIKit

internal import SnapKit

/// The app's bar under the system status bar: the name of what is on screen at the leading end, and the host's
/// accessory at the trailing end.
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

    private let namePill: TopBarNamePill
    private let accessorySlot = UIView()

    /// `logo` is drawn as a template beside the title of an item that shows it.
    public init(logo: UIImage) {
        namePill = TopBarNamePill(logo: logo)
        super.init(frame: .zero)
        namePill.isHidden = true
        setupLayout()
    }

    @available(*, unavailable)
    required init?(coder _: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    /// Shows `item`. A changed title fades over `fadeDuration`.
    public func bind(_ item: TopBarItem, fadeDuration: TimeInterval = TopBarView.titleFadeDuration) {
        namePill.bind(item, fadeDuration: fadeDuration)
        namePill.isHidden = item.title.isEmpty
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

        addSubview(namePill)
        namePill.snp.makeConstraints { make in
            make.leading.equalToSuperview().offset(Constants.sideMargin)
            make.centerY.equalToSuperview()
            make.trailing.lessThanOrEqualTo(accessorySlot.snp.leading).offset(-Constants.spacing)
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
