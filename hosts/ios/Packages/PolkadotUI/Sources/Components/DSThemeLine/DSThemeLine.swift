import DesignSystem
import SwiftUI
import UIKit

/// The theme line with the pill that rides it: Light, the chosen colour, Dark. The pill meets the ends of the line like
/// a soft body: it squashes against an end it reaches, stretches toward a finger pulled on past it, and springs back
/// when let go.
///
/// One touch does one thing. A tap on Light or Dark picks that side; a touch that moves drags the pill wherever it
/// began, Light and Dark included, and holds it where the finger took it; a tap on the bare line glides the pill there.
/// While a finger drags, the knob's colour rises above it, so the colour under the thumb stays in sight.
public struct DSThemeLine: View {
    private let model: DSThemeLineModel

    @State private var touch: Touch?
    @State private var followsFinger = false
    /// Below 0 while a finger pulls on past the left end, above 0 past the right, up to 1.
    @State private var pull = 0.0
    @State private var bumpedEdge = 0
    @State private var bumped = false
    /// Goes back to false when the system takes the touch away, which calls no `onEnded`.
    @GestureState private var touching = false

    public init(model: DSThemeLineModel) {
        self.model = model
    }

    /// Where the knob sits, for a line drawn in `frame`.
    public static func knobCenter(in frame: CGRect, position: Double) -> CGPoint {
        let travel = max(1, frame.width - Metrics.pillWidth)
        return CGPoint(x: frame.minX + Metrics.pillWidth / 2 + position * travel, y: frame.midY)
    }

    public var body: some View {
        GeometryReader { proxy in
            let travel = max(1, proxy.size.width - Metrics.pillWidth)
            ZStack(alignment: .leading) {
                pieces(travel: travel)
                    .offset(x: Metrics.pillWidth / 2)
                    .accessibilityHidden(true)

                pill
                    .overlay { lens }
                    .scaleEffect(x: squash.width, y: squash.height, anchor: squashAnchor)
                    .offset(x: model.position * travel + pull * 8)
                    .animation(followsFinger ? nil : .spring(duration: 0.28), value: model.position)
            }
            .frame(width: proxy.size.width, height: Metrics.touchHeight, alignment: .leading)
            .contentShape(Rectangle())
            .gesture(dragGesture(travel: travel))
            .onChange(of: touching) { _, touching in
                if !touching, touch != nil {
                    finish(cancelled: true)
                }
            }
        }
        .frame(height: Metrics.touchHeight)
        .padding(.vertical, (Metrics.height - Metrics.touchHeight) / 2)
    }
}

private extension DSThemeLine {
    enum Metrics {
        static let pillWidth: CGFloat = 116
        static let height: CGFloat = 42
        /// The line takes a press 12 points above and below the pill.
        static let touchHeight: CGFloat = 66
        static let lineHeight: CGFloat = 9
        static let gap: CGFloat = 3
        static let control: CGFloat = 34
        static let lensLift: CGFloat = 58
    }

    var colors: ThemeColorsProtocol { ThemesRegistry.makeTheme(model.theme).colors }

    func pieces(travel: CGFloat) -> some View {
        let colourWidth = travel * ThemeLine.colourShare
        let whiteWidth = travel - 2 * colourWidth
        return HStack(spacing: Metrics.gap) {
            Capsule()
                .fill(LinearGradient(
                    gradient: ThemeLine.leftGradient(night: model.night),
                    startPoint: .leading,
                    endPoint: .trailing
                ))
                .frame(width: colourWidth - Metrics.gap / 2)
            Capsule()
                .fill(model.night ? Color.black : Color.white)
                .background(
                    Capsule()
                        .strokeBorder(model.night ? Color.white.opacity(0.28) : Color.black.opacity(0.14), lineWidth: 1)
                        .padding(-1)
                )
                .frame(width: max(0, whiteWidth - Metrics.gap))
            Capsule()
                .fill(LinearGradient(
                    gradient: ThemeLine.rightGradient(night: model.night),
                    startPoint: .leading,
                    endPoint: .trailing
                ))
                .frame(width: colourWidth - Metrics.gap / 2)
        }
        .frame(height: Metrics.lineHeight)
    }

    var pill: some View {
        HStack(spacing: 0) {
            modeButton(night: false)
            Spacer(minLength: 0)
            knob
            Spacer(minLength: 0)
            modeButton(night: true)
        }
        .padding(.horizontal, 4)
        .frame(width: Metrics.pillWidth, height: Metrics.height)
        .background(PillGlass(night: model.night))
    }

    var knob: some View {
        let ring = model.night ? Color(red: 0.18, green: 0.184, blue: 0.2) : Color.white
        let pressed = Color.black.opacity(model.isNeutral ? 0 : model.night ? 0.6 : 0.2)
        return Circle()
            .fill(Color(uiColor: model.knobColor).shadow(.inner(color: pressed, radius: 1.5, y: 2)))
            .overlay(Circle().strokeBorder(ring, lineWidth: 2))
            .overlay(
                Circle()
                    .inset(by: 3)
                    .fill(RadialGradient(
                        colors: [.white.opacity(0.35), .white.opacity(0.08)],
                        center: UnitPoint(x: 0.42, y: 0.3),
                        startRadius: 0,
                        endRadius: 16
                    ))
                    .overlay(Circle().inset(by: 3).strokeBorder(Color.white.opacity(0.55), lineWidth: 1.5))
            )
            .frame(width: Metrics.control, height: Metrics.control)
            .shadow(color: .black.opacity(model.isNeutral ? 0.2 : 0), radius: 1.5, y: 1)
            .scaleEffect(touch?.target == .pill || model.isDragging ? 0.92 : 1)
            .animation(.spring(duration: 0.2), value: touch?.target == .pill)
            .accessibilityElement()
            .accessibilityLabel(Text(.themeLineColour))
            .accessibilityAdjustableAction { direction in
                let step = direction == .increment ? 1.0 / 72 : -1.0 / 72
                model.drag(to: model.position + step)
                model.endDrag()
            }
    }

    /// The side already chosen sits pressed into the pill; the other wears the theme's own far tone, its ink by day
    /// and its lightest shade by night, with the paper for the glyph.
    func modeButton(night: Bool) -> some View {
        let chosen = model.night == night
        let fill: Color
        let glyph: Color
        if chosen {
            fill = night ? Color(red: 0.055, green: 0.059, blue: 0.067).opacity(0.8) : Color.white.opacity(0.62)
            glyph = night ? Color(red: 0.957, green: 0.957, blue: 0.961) : Color(red: 0.118, green: 0.125, blue: 0.129)
        } else {
            fill = Color(uiColor: colors.bgSurfaceContainerInverted).opacity(0.92)
            glyph = Color(uiColor: colors.bgSurfaceMain)
        }
        let rim = night
            ? LinearGradient(colors: [.white.opacity(0.35), .white.opacity(0.05)], startPoint: .top, endPoint: .bottom)
            : LinearGradient(colors: [.white, .white.opacity(0.2)], startPoint: .top, endPoint: .bottom)
        let held = touch.map { $0.target == (night ? .dark : .light) && !$0.moved } ?? false
        let depth: ShadowStyle = chosen || held
            ? .inner(color: .black.opacity(model.night ? 0.7 : held ? 0.25 : 0.2), radius: 1.5, y: 2)
            : .drop(color: .black.opacity(model.night ? 0.5 : 0.2), radius: 1.5, y: 1)
        // not a Button: the line's one gesture decides whether a touch here is a tap or the start of a drag
        return Image(systemName: night ? "moon" : "sun.max")
            .font(.system(size: 16, weight: .medium))
            .foregroundStyle(glyph)
            .frame(width: Metrics.control, height: Metrics.control)
            .background(Circle().fill(fill.shadow(depth)))
            .overlay(Circle().strokeBorder(rim, lineWidth: 1))
            .scaleEffect(held ? 0.86 : 1)
            .animation(.spring(duration: 0.2), value: held)
            .accessibilityElement()
            .accessibilityLabel(Text(night ? .themeLineDark : .themeLineLight))
            .accessibilityAddTraits(chosen ? [.isButton, .isSelected] : .isButton)
            .accessibilityAction { model.setNight(night) }
    }

    var lens: some View {
        let ring = model.night ? Color(red: 0.227, green: 0.231, blue: 0.251) : Color.white
        let shadow = Color.black.opacity(model.night ? 0.5 : 0.2)
        return Circle()
            .fill(Color(uiColor: model.knobColor))
            .overlay(Circle().strokeBorder(ring, lineWidth: 3))
            .frame(width: Metrics.control, height: Metrics.control)
            .shadow(color: shadow, radius: 8, y: 6)
            .shadow(color: shadow, radius: 1.5, y: 1)
            .scaleEffect(followsFinger ? 1.4 : 0.7)
            .offset(y: followsFinger ? -Metrics.lensLift : 0)
            .opacity(followsFinger ? 1 : 0)
            .animation(
                followsFinger ? .spring(response: 0.26, dampingFraction: 0.6) : .easeOut(duration: 0.2),
                value: followsFinger
            )
            .allowsHitTesting(false)
            .accessibilityHidden(true)
    }

    var squash: CGSize {
        if pull != 0 {
            return CGSize(width: 1 + 0.045 * abs(pull), height: 1 - 0.035 * abs(pull))
        }
        return bumped ? CGSize(width: 0.97, height: 1.025) : CGSize(width: 1, height: 1)
    }

    var squashAnchor: UnitPoint {
        if pull != 0 {
            return pull < 0 ? .trailing : .leading
        }
        return bumpedEdge < 0 ? .leading : .trailing
    }

    /// What a touch began on, and how far from the knob's centre it took hold of the pill.
    struct Touch {
        enum Target {
            case light
            case dark
            case pill
            case line
        }

        let target: Target
        let grab: CGFloat
        var moved = false

        /// How far a finger goes before a touch becomes a drag. Light and Dark wait longer, so a tap a little off
        /// still picks the side.
        var slop: CGFloat {
            target == .light || target == .dark ? 6 : 3
        }
    }

    func dragGesture(travel: CGFloat) -> some Gesture {
        DragGesture(minimumDistance: 0)
            .updating($touching) { _, touching, _ in touching = true }
            .onChanged { value in
                var current = touch ?? begin(at: value.startLocation, travel: travel)
                if !current.moved, abs(value.translation.width) > current.slop {
                    current.moved = true
                    followsFinger = true
                }
                touch = current
                guard current.moved || current.target == .line else { return }
                let raw = (value.location.x - current.grab - Metrics.pillWidth / 2) / travel
                let previous = model.position
                model.drag(to: raw)
                bumpIfReachingEnd(from: previous, to: model.position, glides: !followsFinger)
                pullPastEnd(raw: raw, travel: travel)
            }
            .onEnded { _ in finish(cancelled: false) }
    }

    /// A touch the system cancelled picks no side: the pill only settles where the finger left it.
    func finish(cancelled: Bool) {
        let ended = touch
        touch = nil
        followsFinger = false
        if pull != 0 {
            withAnimation(.spring(response: 0.34, dampingFraction: 0.5)) { pull = 0 }
        }
        guard let ended else { return }
        switch ended.target {
        case .light where !ended.moved,
             .dark where !ended.moved:
            let night = ended.target == .dark
            if !cancelled, night != model.night {
                model.setNight(night)
                UIImpactFeedbackGenerator(style: .light).impactOccurred(intensity: 0.7)
            }
        case .pill where !ended.moved:
            break
        default:
            model.endDrag()
        }
    }

    func begin(at point: CGPoint, travel: CGFloat) -> Touch {
        let x = point.x - model.position * travel
        guard (0 ... Metrics.pillWidth).contains(x) else {
            return Touch(target: .line, grab: 0)
        }
        let grab = x - Metrics.pillWidth / 2
        // a side button, its inset from the pill's edge and a little of the gap to the knob
        let side = Metrics.control + 4
        if x < side {
            return Touch(target: .light, grab: grab)
        }
        if x > Metrics.pillWidth - side {
            return Touch(target: .dark, grab: grab)
        }
        return Touch(target: .pill, grab: grab)
    }

    func pullPastEnd(raw: Double, travel: CGFloat) {
        let side: Double = raw < 0 ? -1 : raw > 1 ? 1 : 0
        guard side != 0 else {
            pull = 0
            return
        }
        let past = side < 0 ? -raw : raw - 1
        pull = side * (1 - exp(-past * travel / 70))
    }

    func bumpIfReachingEnd(from previous: Double, to position: Double, glides: Bool) {
        let end: (Double) -> Int = { $0 <= 0.02 ? -1 : $0 >= 0.98 ? 1 : 0 }
        let edge = end(position)
        guard edge != 0, end(previous) != edge else { return }
        Task { @MainActor in
            if glides {
                try? await Task.sleep(for: .milliseconds(220))
            }
            bumpedEdge = edge
            withAnimation(.easeOut(duration: 0.1)) { bumped = true }
            withAnimation(.spring(duration: 0.2).delay(0.1)) { bumped = false }
            UIImpactFeedbackGenerator(style: .soft).impactOccurred(intensity: 0.6)
        }
    }
}

/// Liquid glass, as the app's dock and buttons: a thin clear body that lets the line through, with a light rim
/// brightest at the top left and bottom right corners.
private struct PillGlass: View {
    let night: Bool

    var body: some View {
        let shape = Capsule()
        ZStack {
            if #available(iOS 26, *) {
                Color.clear.glassEffect(.clear, in: shape)
            } else {
                shape
                    .fill(.ultraThinMaterial)
                    .shadow(color: .black.opacity(night ? 0.4 : 0.1), radius: 7, y: 4)
            }
            shape.fill(night ? Color(red: 0.165, green: 0.169, blue: 0.184).opacity(0.38) : Color.white.opacity(0.3))
            shape.strokeBorder(rim, lineWidth: 1)
        }
    }

    private var rim: LinearGradient {
        let stops: [(Double, Double)] = night
            ? [(0.45, 0), (0.15, 0.14), (0.03, 0.38), (0.02, 0.62), (0.12, 0.86), (0.35, 1)]
            : [(0.9, 0), (0.35, 0.14), (0, 0.38), (0, 0.62), (0.28, 0.86), (0.7, 1)]
        return LinearGradient(
            stops: stops.map { Gradient.Stop(color: .white.opacity($0.0), location: $0.1) },
            startPoint: .topLeading,
            endPoint: .bottomTrailing
        )
    }
}
