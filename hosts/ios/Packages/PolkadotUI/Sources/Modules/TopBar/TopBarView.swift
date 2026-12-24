import DesignSystem
import UIKit

internal import SnapKit

/// The app's bar under the system status bar: Back, the name of what is on screen and its buttons, and the host's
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

    private let logo: UIImage
    private var contentView: TopBarContentView
    /// The content a crossfade brings in. Nil while none runs.
    private var incomingContentView: TopBarContentView?
    private let accessorySlot = TopBarAccessorySlot()

    /// `logo` is drawn as a template beside the title of an item that shows it.
    public init(logo: UIImage) {
        self.logo = logo
        contentView = TopBarContentView(logo: logo)
        super.init(frame: .zero)
        setupLayout()
    }

    @available(*, unavailable)
    required init?(coder _: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    /// Shows `item`. What changed fades and moves over `fadeDuration`, or changes at once when it is zero. Does
    /// nothing while a crossfade runs, so bind again when it ends.
    public func bind(_ item: TopBarItem, fadeDuration: TimeInterval = TopBarView.titleFadeDuration) {
        guard incomingContentView == nil else {
            return
        }
        contentView.bind(item, fadeDuration: fadeDuration)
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

// MARK: - Crossfade

/// A change of content that an animation of the caller drives, such as one that follows a finger. The accessory stays
/// as it is.
public extension TopBarView {
    /// Lays out `item` over the current content, still unseen.
    func beginCrossfade(to item: TopBarItem) {
        endCrossfade(isCancelled: true)

        UIView.performWithoutAnimation {
            let incoming = TopBarContentView(logo: logo)
            incoming.bind(item, fadeDuration: 0)
            incoming.alpha = 0
            incoming.isUserInteractionEnabled = false
            install(incoming)
            layoutIfNeeded()
            incomingContentView = incoming
        }
    }

    /// Shows the incoming content in place of the current one. Call it inside the animation. Does nothing without a
    /// crossfade.
    func showCrossfadeTarget() {
        guard let incomingContentView else {
            return
        }
        incomingContentView.alpha = 1
        contentView.alpha = 0
    }

    /// Keeps the incoming content, or the one it was to replace when cancelled.
    func endCrossfade(isCancelled: Bool) {
        guard let incoming = incomingContentView else {
            return
        }
        incomingContentView = nil

        let kept = isCancelled ? contentView : incoming
        let dropped = isCancelled ? incoming : contentView
        dropped.removeFromSuperview()
        kept.alpha = 1
        kept.isUserInteractionEnabled = true
        contentView = kept
    }
}

private extension TopBarView {
    func setupLayout() {
        snp.makeConstraints { make in
            make.height.equalTo(Self.height)
        }

        addSubview(accessorySlot)
        accessorySlot.snp.makeConstraints { make in
            make.trailing.equalToSuperview().inset(DSSpacings.smallIncreased)
            make.top.bottom.equalToSuperview()
            make.width.equalTo(0).priority(.low)
        }

        install(contentView)
    }

    func install(_ content: TopBarContentView) {
        insertSubview(content, belowSubview: accessorySlot)
        content.snp.makeConstraints { make in
            make.leading.top.bottom.equalToSuperview()
            make.trailing.equalTo(accessorySlot.snp.leading)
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
