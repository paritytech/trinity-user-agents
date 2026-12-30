import DesignSystem
import UIKit

internal import SnapKit

/// The controls of a `TopBarView`: Back, the name of what is on screen and its buttons, and the host's accessory at
/// the trailing end.
final class TopBarControlsView: UIView {
    static let height: CGFloat = 44

    var accessoryView: UIView? {
        didSet { replaceAccessory(oldValue) }
    }

    private let logo: UIImage
    private var contentView: TopBarContentView
    /// The content a crossfade brings in. Nil while none runs.
    private var incomingContentView: TopBarContentView?
    private let accessorySlot = TopBarAccessorySlot()

    init(logo: UIImage) {
        self.logo = logo
        contentView = TopBarContentView(logo: logo)
        super.init(frame: .zero)
        setupLayout()
    }

    @available(*, unavailable)
    required init?(coder _: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func bind(_ item: TopBarItem, fadeDuration: TimeInterval) {
        guard incomingContentView == nil else {
            return
        }
        contentView.bind(item, fadeDuration: fadeDuration)
    }

    /// Only a control takes a touch. Every other touch reaches the content under the bar.
    override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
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

extension TopBarControlsView {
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

    func showCrossfadeTarget() {
        guard let incomingContentView else {
            return
        }
        incomingContentView.alpha = 1
        contentView.alpha = 0
    }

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

private extension TopBarControlsView {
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
