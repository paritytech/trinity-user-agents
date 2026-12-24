import SwiftUI
import DesignSystem

struct NetworksIndicatorView: View {
    static let diameter: CGFloat = 24

    let summary: NetworksSummary

    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        ZStack {
            track
            dots
            sign
        }
        .frame(width: Self.diameter, height: Self.diameter)
        .animation(.easeInOut(duration: 0.3), value: summary)
        .accessibilityHidden(true)
    }
}

private extension NetworksIndicatorView {
    static let lineWidth: CGFloat = 3
    static let iconDiameter: CGFloat = 10
    static let signalBarsWidth: CGFloat = 9
    static let strokeWidth: CGFloat = 2.4
    static let pulseDuration: TimeInterval = 0.8

    /// Angle between the lowest point of the ring and each end of the arc.
    static let halfGapDegrees: Double = 65
    static let dotStepDegrees: Double = 24

    var track: some View {
        Circle()
            .inset(by: Self.lineWidth / 2)
            .trim(from: Self.halfGapDegrees / 360, to: 1 - Self.halfGapDegrees / 360)
            .stroke(
                Color.monochrome(.fgPrimary).opacity(0.2),
                style: StrokeStyle(lineWidth: Self.lineWidth, lineCap: .round)
            )
            .rotationEffect(.degrees(90))
    }

    var dots: some View {
        ForEach(Array(summary.networks.enumerated()), id: \.element.id) { index, network in
            Circle()
                .fill(network.condition.color(fine: .monochrome(.fgPrimary)))
                .frame(width: Self.lineWidth, height: Self.lineWidth)
                .offset(y: (Self.diameter - Self.lineWidth) / 2)
                .rotationEffect(.degrees(dotDegrees(at: index)))
        }
    }

    /// Clockwise from the lowest point of the ring, so the first dot, on the left, has the largest angle.
    func dotDegrees(at index: Int) -> Double {
        let middleIndex = Double(summary.networks.count - 1) / 2
        return (middleIndex - Double(index)) * Self.dotStepDegrees
    }

    @ViewBuilder
    var sign: some View {
        switch summary.sign {
        case .none:
            EmptyView()
        case let .network(network):
            networkSign(for: network)
                .id(network.id)
                .transition(.opacity)
        case let .several(condition):
            sharedSign(for: condition)
                .transition(.opacity)
        }
    }

    /// The pulse follows the clock rather than a repeating animation, which may stop for good when the bar leaves the
    /// window under a full-screen product.
    @ViewBuilder
    func networkSign(for network: NetworksSummary.Network) -> some View {
        if network.condition == .connecting, !reduceMotion {
            TimelineView(.periodic(from: Self.pulseStart, by: Self.pulseDuration)) { context in
                let isDimmed = Self.isPulseDimmed(at: context.date)

                networkIcon(for: network)
                    .opacity(isDimmed ? 0.3 : 1)
                    .animation(.easeInOut(duration: Self.pulseDuration), value: isDimmed)
            }
        } else {
            networkIcon(for: network)
        }
    }

    func networkIcon(for network: NetworksSummary.Network) -> some View {
        Image(network.icon.imageResource)
            .resizable()
            .scaledToFit()
            .foregroundStyle(network.condition.color(fine: .monochrome(.fgPrimary)))
            .frame(width: Self.iconDiameter, height: Self.iconDiameter)
    }

    static let pulseStart = Date(timeIntervalSinceReferenceDate: 0)

    static func isPulseDimmed(at date: Date) -> Bool {
        let elapsedPulses = (date.timeIntervalSince(pulseStart) / pulseDuration).rounded()
        return Int(elapsedPulses).isMultiple(of: 2)
    }

    @ViewBuilder
    func sharedSign(for condition: NetworkCondition) -> some View {
        switch condition {
        case .fine:
            EmptyView()
        case .slow:
            exclamationMark
                .foregroundStyle(condition.color(fine: .monochrome(.fgPrimary)))
        case .offline:
            cross
                .foregroundStyle(condition.color(fine: .monochrome(.fgPrimary)))
        case .connecting:
            SignalBarsView(condition: condition, width: Self.signalBarsWidth)
        }
    }

    var exclamationMark: some View {
        VStack(spacing: 1) {
            Capsule()
                .frame(width: Self.strokeWidth, height: 8)
            Circle()
                .frame(width: Self.strokeWidth, height: Self.strokeWidth)
        }
    }

    var cross: some View {
        ZStack {
            ForEach([45.0, -45.0], id: \.self) { angle in
                Capsule()
                    .frame(width: 10.5, height: Self.strokeWidth)
                    .rotationEffect(.degrees(angle))
            }
        }
    }
}

#if DEBUG
    #Preview {
        HStack(spacing: DSSpacings.mediumIncreased) {
            NetworksIndicatorView(summary: .preview())
            NetworksIndicatorView(summary: .preview([.assetHub: .slow]))
            NetworksIndicatorView(summary: .preview([.statementStore: .offline]))
            NetworksIndicatorView(summary: .preview([.bulletin: .connecting]))
            NetworksIndicatorView(summary: .preview([.assetHub: .slow, .bulletin: .slow]))
            NetworksIndicatorView(summary: .preview([.assetHub: .offline, .statementStore: .offline]))
            NetworksIndicatorView(summary: .preview([.assetHub: .connecting, .statementStore: .connecting]))
        }
        .padding()
    }
#endif
