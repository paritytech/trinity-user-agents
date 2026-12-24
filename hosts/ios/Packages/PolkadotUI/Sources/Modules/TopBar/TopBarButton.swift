import UIKit

internal import SnapKit

/// A control of the Top bar on a glass capsule, which is a circle when the control is as wide as it is tall.
public class TopBarButton: UIButton {
    static let height: CGFloat = 40

    /// False for a control that does nothing on a tap, so a touch gives no feedback.
    var isActionable = true {
        didSet { updatePressedState() }
    }

    let glassView = TopBarGlassView()

    private let touchFeedback = UIImpactFeedbackGenerator(style: .light)

    override public var isHighlighted: Bool {
        didSet { updatePressedState() }
    }

    override public init(frame: CGRect) {
        super.init(frame: frame)
        setupGlass()
        showsLargeContentViewer = true
        addInteraction(UILargeContentViewerInteraction())
        addAction(UIAction { [weak self] _ in self?.playTouchFeedback() }, for: .touchDown)
    }

    @available(*, unavailable)
    public required init?(coder _: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    override public func point(inside point: CGPoint, with _: UIEvent?) -> Bool {
        let horizontalReach = max(0, Self.minimumTouchLength - bounds.width) / 2
        let verticalReach = max(0, Self.minimumTouchLength - bounds.height) / 2
        return bounds.insetBy(dx: -horizontalReach, dy: -verticalReach).contains(point)
    }
}

private extension TopBarButton {
    static let minimumTouchLength: CGFloat = 44

    func setupGlass() {
        addSubview(glassView)
        glassView.snp.makeConstraints { make in
            make.edges.equalToSuperview()
        }
        snp.makeConstraints { make in
            make.height.equalTo(Self.height)
        }
    }

    func updatePressedState() {
        glassView.isPressed = isHighlighted && isActionable
    }

    func playTouchFeedback() {
        guard isActionable else {
            return
        }
        touchFeedback.impactOccurred()
    }
}
