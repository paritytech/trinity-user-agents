import Observation
import SwiftUI
import UIKit

/// The Docklet's glass in a capsule that fills the view, behind the content of a Top bar control.
final class TopBarGlassView: UIView {
    var isPressed: Bool {
        get { model.isPressed }
        set { model.isPressed = newValue }
    }

    /// Keeps the glass bright without the swell of a press, such as while the control's menu is open.
    var isLit: Bool {
        get { model.isLit }
        set { model.isLit = newValue }
    }

    private let model: TopBarGlassModel
    private let hostingController: UIHostingController<TopBarGlass>
    private var resizeAnimation: Animation?

    override init(frame: CGRect) {
        let model = TopBarGlassModel()
        self.model = model
        hostingController = UIHostingController(rootView: TopBarGlass(model: model))
        // A screen may count the bar into its own top safe area, which would push the glass out of place.
        hostingController.safeAreaRegions = []

        super.init(frame: frame)

        isUserInteractionEnabled = false
        hostingController.view.backgroundColor = .clear
        addSubview(hostingController.view)
    }

    @available(*, unavailable)
    required init?(coder _: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    /// SwiftUI draws at a new view size at once, even inside a UIKit animation, so the model carries the size and
    /// SwiftUI animates it.
    override func layoutSubviews() {
        super.layoutSubviews()

        UIView.performWithoutAnimation {
            hostingController.view.frame = bounds
        }
        guard model.size != bounds.size else {
            return
        }
        withAnimation(resizeAnimation) {
            model.size = bounds.size
        }
    }

    /// Animates the glass to the size that `layout` gives the view.
    func animateResize(over duration: TimeInterval, layout: () -> Void) {
        resizeAnimation = .easeInOut(duration: duration)
        layout()
        resizeAnimation = nil
    }
}

@Observable
private final class TopBarGlassModel {
    var size = CGSize.zero
    var isPressed = false
    var isLit = false
}

private struct TopBarGlass: View {
    let model: TopBarGlassModel

    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        Color.clear
            .overlay(alignment: .topLeading) { glass }
    }
}

private extension TopBarGlass {
    static let capsule = Capsule(style: .continuous)
    static let swell: CGFloat = 3
    static let litOpacity: Double = 0.12
    static let pressCurve: Animation = .timingCurve(0.3, 1.25, 0.5, 1, duration: 0.34)

    var isBright: Bool { model.isPressed || model.isLit }

    var outset: CGFloat { model.isPressed && !reduceMotion ? Self.swell : 0 }

    var glass: some View {
        DSDockletGlass(shape: Self.capsule)
            .overlay { Color.white.opacity(isBright ? Self.litOpacity : 0) }
            .clipShape(Self.capsule)
            .overlay {
                Self.capsule
                    .strokeBorder(DSTabBarStyle.Palette.strokeGlass, lineWidth: DSTabBarStyle.strokeWidth)
            }
            .frame(width: model.size.width + 2 * outset, height: model.size.height + 2 * outset)
            .padding(-outset)
            .animation(Self.pressCurve, value: model.isPressed)
            .animation(Self.pressCurve, value: model.isLit)
    }
}
