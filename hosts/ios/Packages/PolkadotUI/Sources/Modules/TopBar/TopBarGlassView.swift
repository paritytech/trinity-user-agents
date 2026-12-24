import UIKit

internal import SnapKit

/// The system's regular glass in a capsule that fills the view, with the content of a Top bar control on it. It has no
/// colour of the theme, and is light or dark with its context. The content uses `monochrome` colours to match. Before
/// iOS 26 it is a thin blur with an outline, since the blur alone does not show on a plain background.
final class TopBarGlassView: UIView {
    /// Holds the content. It keeps its size when a press swells the glass.
    let contentView = UIView()

    var isPressed = false {
        didSet { animatePress(from: oldValue, to: isPressed) }
    }

    /// Keeps the glass bright without the swell of a press, such as while the control's menu is open.
    var isLit = false {
        didSet { animatePress(from: oldValue, to: isLit) }
    }

    private let effectView = UIVisualEffectView(effect: TopBarGlassView.makeEffect())
    private let lightView = UIView()
    private var resizeDuration: TimeInterval = 0

    override init(frame: CGRect) {
        super.init(frame: frame)
        isUserInteractionEnabled = false
        setupLayout()
    }

    @available(*, unavailable)
    required init?(coder _: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    override func layoutSubviews() {
        super.layoutSubviews()

        guard resizeDuration > 0 else {
            UIView.performWithoutAnimation(placeEffect)
            return
        }
        UIView.animate(withDuration: resizeDuration, animations: placeEffect)
    }

    /// Animates the glass to the size that `layout` gives the view.
    func animateResize(over duration: TimeInterval, layout: () -> Void) {
        resizeDuration = duration
        layout()
        resizeDuration = 0
    }
}

private extension TopBarGlassView {
    static let swell: CGFloat = 3
    static let litOpacity: CGFloat = 0.12
    static let outlineWidth: CGFloat = 0.5
    static let outlineOpacity: CGFloat = 0.2
    static let pressDuration: TimeInterval = 0.34

    static func makeEffect() -> UIVisualEffect {
        if #available(iOS 26, *) {
            UIGlassEffect(style: .regular)
        } else {
            UIBlurEffect(style: .systemThinMaterial)
        }
    }

    func setupLayout() {
        if #available(iOS 26, *) {
            effectView.cornerConfiguration = .capsule()
        } else {
            effectView.clipsToBounds = true
            effectView.layer.borderWidth = Self.outlineWidth
            applyOutlineColor()
            registerForTraitChanges([UITraitUserInterfaceStyle.self]) { (view: Self, _) in
                view.applyOutlineColor()
            }
        }
        addSubview(effectView)

        lightView.backgroundColor = .white
        lightView.alpha = 0
        effectView.contentView.addSubview(lightView)

        effectView.contentView.addSubview(contentView)
        contentView.snp.makeConstraints { make in
            make.edges.equalTo(self)
        }
    }

    func applyOutlineColor() {
        let color = UIColor.monochrome(.fgPrimary).resolvedColor(with: traitCollection)
        effectView.layer.borderColor = color.withAlphaComponent(Self.outlineOpacity).cgColor
    }

    func placeEffect() {
        let outset = isPressed && !UIAccessibility.isReduceMotionEnabled ? Self.swell : 0
        effectView.frame = bounds.insetBy(dx: -outset, dy: -outset)
        lightView.frame = effectView.bounds
        lightView.layer.cornerRadius = lightView.bounds.height / 2
        if #unavailable(iOS 26) {
            effectView.layer.cornerRadius = effectView.bounds.height / 2
        }
        effectView.layoutIfNeeded()
    }

    func animatePress(from oldValue: Bool, to newValue: Bool) {
        guard oldValue != newValue else {
            return
        }
        UIViewPropertyAnimator(
            duration: Self.pressDuration,
            controlPoint1: CGPoint(x: 0.3, y: 1.25),
            controlPoint2: CGPoint(x: 0.5, y: 1)
        ) { [self] in
            lightView.alpha = isPressed || isLit ? Self.litOpacity : 0
            placeEffect()
        }.startAnimation()
    }
}
