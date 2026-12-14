import DesignSystem
import SwiftUI
import TrUAPIHost

/// A session's timeline: its three milestones, labelled, on one line with two
/// dots between each. The line is green up to where the session stands and,
/// while the session moves, keeps charging towards the next dot. Done
/// milestones are a green check, upcoming ones grey, and a failed one red.
struct FundingStepBar: View {
    enum State: Equatable {
        case done
        case current(isAmber: Bool)
        case upcoming
        case failed
    }

    struct Step: Equatable {
        let title: String
        let state: State
    }

    let steps: [Step]
    /// How far the session is past the last done milestone: 0 at it, then 1
    /// or 2 for the dots towards the next.
    var between = 1
    /// How far the line has charged past where the session stands, as a share
    /// of the way to the next dot. It never reaches the dot: only a report
    /// moves the session there.
    var charge: CGFloat = 0
    /// Whether the session is being worked on rather than waiting on the user.
    var isMoving = false

    /// The points between two milestones, the second one included.
    static let pointsPerStep = 3
    /// How long the highlight takes to run along the filled line.
    static let shimmerDuration: TimeInterval = 1.3

    private static let size: CGFloat = 22
    private static let dot: CGFloat = 8
    private static let head: CGFloat = 10
    private static let line: CGFloat = 3

    /// Which dot towards the next milestone a band stands at.
    static func between(_ band: FundingBand?) -> Int {
        switch band {
        case .checkingPayment,
             .adding,
             .sending: 2
        default: 1
        }
    }

    /// The point the session stands at, counting milestones and the dots
    /// between them from the first milestone at 0.
    static func position(steps: [Step], between: Int) -> Int {
        let done = steps.prefix { $0.state == .done }.count
        guard done > 0 else { return 0 }
        let lastDone = (done - 1) * pointsPerStep
        guard done < steps.count, case .current = steps[done].state else { return lastDone }
        return lastDone + between
    }

    /// A milestone's name; a withdrawal's second one is the provider's.
    static func title(_ step: FundingStep, direction: FundingDirection) -> String {
        switch step {
        case .started: String(localized: .Funding.progressStepStarted)
        case .received:
            String(localized: direction == .out ? .Funding.progressStepReceivedOut : .Funding.progressStepReceived)
        case .added: String(localized: .Funding.progressStepAdded)
        case .sent: String(localized: .Funding.progressStepSent)
        }
    }

    var body: some View {
        GeometryReader { geometry in
            let span = max(geometry.size.width - Self.size, 0)
            ZStack(alignment: .leading) {
                track(span: span)
                dots(span: span)
                milestones(span: span)
                if let current {
                    FundingStepBarHead(color: headColor(isAmber: current), pulses: isMoving, size: Self.head)
                        .offset(x: Self.size / 2 + filled(span: span) - Self.head / 2)
                }
            }
            .frame(height: Self.size)
        }
        .frame(height: Self.size)
        .padding(.bottom, 20)
        .padding(.horizontal, DSSpacings.medium)
        .animation(.easeInOut, value: steps)
        .animation(.easeInOut, value: between)
    }
}

private extension FundingStepBar {
    var position: Int {
        Self.position(steps: steps, between: between)
    }

    var lastPoint: Int {
        max((steps.count - 1) * Self.pointsPerStep, 1)
    }

    /// Whether the current step is amber, while the session has one.
    var current: Bool? {
        steps.lazy.compactMap { step -> Bool? in
            if case let .current(isAmber) = step.state { return isAmber }
            return nil
        }.first
    }

    func offset(of point: Int, span: CGFloat) -> CGFloat {
        span * CGFloat(point) / CGFloat(lastPoint)
    }

    func filled(span: CGFloat) -> CGFloat {
        let charged = current == nil ? 0 : min(max(charge, 0), 1)
        return min(span * (CGFloat(position) + charged) / CGFloat(lastPoint), span)
    }

    func track(span: CGFloat) -> some View {
        ZStack(alignment: .leading) {
            Capsule()
                .fill(Color.bgSurfaceNested)
                .frame(width: span, height: Self.line)
            Capsule()
                .fill(Color.fgSuccess)
                .frame(width: filled(span: span), height: Self.line)
                .overlay {
                    if isMoving, current != nil {
                        FundingStepBarShimmer()
                    }
                }
                .clipShape(Capsule())
        }
        .offset(x: Self.size / 2)
    }

    func dots(span: CGFloat) -> some View {
        ForEach(0 ... lastPoint, id: \.self) { point in
            if !point.isMultiple(of: Self.pointsPerStep) {
                Circle()
                    .fill(point <= position ? Color.fgSuccess : Color.bgSurfaceNested)
                    .frame(width: Self.dot, height: Self.dot)
                    .offset(x: Self.size / 2 + offset(of: point, span: span) - Self.dot / 2)
            }
        }
    }

    func milestones(span: CGFloat) -> some View {
        ForEach(Array(steps.enumerated()), id: \.offset) { index, step in
            mark(step.state)
                .overlay(alignment: .top) {
                    Text(verbatim: step.title)
                        .typography(.labelSmallEmphasized)
                        .foregroundStyle(labelColor(step.state))
                        .lineLimit(1)
                        .fixedSize()
                        .offset(y: Self.size + DSSpacings.extraSmall)
                }
                .offset(x: offset(of: index * Self.pointsPerStep, span: span))
        }
    }

    @ViewBuilder
    func mark(_ state: State) -> some View {
        switch state {
        case .done:
            symbol("checkmark", color: .fgStaticWhite)
                .background(Color.fgSuccess, in: Circle())
        case .current,
             .upcoming:
            symbol("checkmark", color: .fgTertiary)
                .background(Color.bgSurfaceNested, in: Circle())
        case .failed:
            symbol("xmark", color: .fgStaticWhite)
                .background(Color.fgError, in: Circle())
        }
    }

    func symbol(_ name: String, color: Color) -> some View {
        Image(systemName: name)
            .font(.system(size: 10, weight: .bold))
            .foregroundStyle(color)
            .frame(width: Self.size, height: Self.size)
    }

    /// Where the session stands: amber when slow, green while it moves, and
    /// white while it waits on the user.
    func headColor(isAmber: Bool) -> Color {
        if isAmber { return .fgWarning }
        return isMoving ? .fgSuccess : .fgPrimary
    }

    func labelColor(_ state: State) -> Color {
        switch state {
        case .done: .fgSuccess
        case .current,
             .upcoming: .fgTertiary
        case .failed: .fgError
        }
    }
}

/// The dot at the end of the line, with a halo that pulses while the session
/// moves.
private struct FundingStepBarHead: View {
    let color: Color
    let pulses: Bool
    let size: CGFloat

    @State private var isExpanded = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        Circle()
            .fill(color)
            .frame(width: size, height: size)
            .background {
                if pulses, !reduceMotion {
                    Circle()
                        .fill(color)
                        .scaleEffect(isExpanded ? 2 : 1)
                        .opacity(isExpanded ? 0 : 0.5)
                        .onAppear {
                            withAnimation(.easeOut(duration: 1.4).repeatForever(autoreverses: false)) {
                                isExpanded = true
                            }
                        }
                        .onDisappear { isExpanded = false }
                }
            }
    }
}

/// A highlight that keeps running along the whole filled line. It follows the
/// clock rather than an animation, so the line's own slow charge cannot take
/// it over.
private struct FundingStepBarShimmer: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    /// The highlight's share of the line, and its least width.
    private static let share: CGFloat = 0.35
    private static let minWidth: CGFloat = 36

    var body: some View {
        if !reduceMotion {
            TimelineView(.animation) { context in
                GeometryReader { geometry in
                    let width = max(geometry.size.width * Self.share, Self.minWidth)
                    LinearGradient(
                        colors: [.clear, Color.fgStaticWhite.opacity(0.8), .clear],
                        startPoint: .leading,
                        endPoint: .trailing
                    )
                    .frame(width: width)
                    .offset(x: (geometry.size.width + width) * Self.phase(at: context.date) - width)
                }
            }
        }
    }

    private static func phase(at date: Date) -> CGFloat {
        let run = FundingStepBar.shimmerDuration
        return date.timeIntervalSinceReferenceDate.truncatingRemainder(dividingBy: run) / run
    }
}
