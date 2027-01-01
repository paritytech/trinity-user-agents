import SwiftUI
import DesignSystem

struct SignalBarsView: View {
    let condition: NetworkCondition

    var width: CGFloat = 14

    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        ZStack {
            if condition == .connecting, !reduceMotion {
                TimelineView(.periodic(from: Self.cycleStart, by: Self.stepDuration)) { context in
                    let litCount = Self.connectingLitCount(at: context.date)

                    bars(litCount: litCount)
                        .animation(.easeOut(duration: Self.stepDuration), value: litCount)
                }
                .transition(.opacity)
            } else {
                bars(litCount: condition == .slow ? 2 : Self.barCount)
                    .transition(.opacity)
            }
        }
        .frame(width: width, height: height)
        .accessibilityHidden(true)
    }
}

private extension SignalBarsView {
    static let barCount = 4

    static let stepDuration: TimeInterval = 0.15

    /// 1.2 s: the bars light up in the first four steps, stay lit, and go dark for the last one.
    static let stepsPerCycle = 8

    /// One start for every instance, so that all the bars on screen run in step.
    static let cycleStart = Date(timeIntervalSinceReferenceDate: 0)

    static func connectingLitCount(at date: Date) -> Int {
        let elapsedSteps = (date.timeIntervalSince(cycleStart) / stepDuration).rounded()
        let step = Int(elapsedSteps) % stepsPerCycle
        return step == stepsPerCycle - 1 ? 0 : min(step + 1, barCount)
    }

    var height: CGFloat { width * 0.8 }

    var barWidth: CGFloat { width * 0.18 }

    var barSpacing: CGFloat {
        (width - barWidth * CGFloat(Self.barCount)) / CGFloat(Self.barCount - 1)
    }

    var litColor: Color {
        let color = condition.color(fine: .monochrome(.fgSecondary))
        return condition == .offline ? color.opacity(0.5) : color
    }

    func bars(litCount: Int) -> some View {
        HStack(alignment: .bottom, spacing: barSpacing) {
            ForEach(0 ..< Self.barCount, id: \.self) { index in
                RoundedRectangle(cornerRadius: barWidth / 3)
                    .fill(index < litCount ? litColor : Color.monochrome(.fgPrimary).opacity(0.2))
                    .frame(width: barWidth, height: barHeight(at: index))
            }
        }
    }

    func barHeight(at index: Int) -> CGFloat {
        let shortest = height * 0.35
        return shortest + (height - shortest) * CGFloat(index) / CGFloat(Self.barCount - 1)
    }
}

#if DEBUG
    #Preview {
        HStack(spacing: DSSpacings.large) {
            SignalBarsView(condition: .fine)
            SignalBarsView(condition: .slow)
            SignalBarsView(condition: .offline)
            SignalBarsView(condition: .connecting)
        }
        .padding()
    }
#endif
