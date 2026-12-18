import DesignSystem
import SwiftUI
import UIKit

public struct MinimalOnboardingViewLayout: View {
    public let viewModel: MinimalOnboardingViewModel

    @State private var keyboardTop: CGFloat?
    @State private var headerBottom: CGFloat = 0
    @State private var questionHeight: CGFloat = 0
    /// Where the question and the name sit while nothing lifts them.
    @State private var nameSpan: ClosedRange<CGFloat>?

    public init(viewModel: MinimalOnboardingViewModel) {
        self.viewModel = viewModel
        UIFont.registerAllFontsIfNeeded()
    }

    private var paper: Color { Color(uiColor: viewModel.paper) }
    private var ink: Color { Color(uiColor: viewModel.ink) }

    /// The screen opens with the keyboard up, the generated name in the field and the caret at its end. The screen
    /// does not move for it: the theme line and Continue wait under the keys until it goes down. Only on a screen too
    /// short for the hint to clear the keys do the question and the name rise, by as much as that takes; where rising
    /// as far as the header is still not enough, the name and its number shrink. The question always stays.
    public var body: some View {
        content
            .ignoresSafeArea(.keyboard, edges: .bottom)
            .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillChangeFrameNotification)) {
                followKeyboard($0)
            }
            .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillHideNotification)) {
                followKeyboard($0, hiding: true)
            }
    }

    private var content: some View {
        VStack(alignment: .leading, spacing: 0) {
            header
                .onGeometryChange(for: CGFloat.self) { $0.frame(in: .global).maxY } action: { headerBottom = $0 }
            gap(weight: 3)
            VStack(alignment: .leading, spacing: 0) {
                title
                nameBlock
            }
            .offset(y: -lift)
            // read after the offset, which moves only the drawing: this is where they sit unlifted
            .onGeometryChange(for: ClosedRange<CGFloat>.self) { proxy in
                let frame = proxy.frame(in: .global)
                return frame.minY ... frame.maxY
            } action: { nameSpan = $0 }
            gap(weight: 4)
            DSThemeLine(model: viewModel.line)
            footer
        }
        .padding(.horizontal, Metrics.edge)
        .padding(.bottom, 8)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .background {
            paper
                .ignoresSafeArea()
                .onTapGesture(perform: Self.dismissKeyboard)
        }
        .allowsHitTesting(!viewModel.isCreating)
        // stepping between the white piece and a colour mid-drag glides instead of jumping
        .animation(.easeOut(duration: 0.32), value: viewModel.line.isNeutral)
        .animation(viewModel.line.isDragging ? nil : .easeOut(duration: 0.28), value: viewModel.line.theme)
    }

    private static func dismissKeyboard() {
        UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil)
    }

    /// The space above and below the name, in the frames' proportions (131 : 174).
    private func gap(weight: Int) -> some View {
        ForEach(0 ..< weight, id: \.self) { _ in
            Spacer(minLength: 4)
        }
    }
}

private extension MinimalOnboardingViewLayout {
    /// How far the question and the name rise so the hint's line under the name clears the keys, never so far that
    /// the question meets the header.
    var lift: CGFloat {
        guard let keyboardTop, let nameSpan else { return 0 }
        let needed = nameSpan.upperBound + Metrics.hintRoom - keyboardTop
        let room = nameSpan.lowerBound - headerLimit
        return max(0, min(needed, room))
    }

    /// The name's size with the keyboard up: as large as fits between the question and the hint's line.
    var nameSize: CGFloat {
        guard let keyboardTop else { return UsernameTextView.fullSize }
        return NameFit.size(fitting: keyboardTop - Metrics.hintRoom - headerLimit - questionHeight)
    }

    var headerLimit: CGFloat {
        headerBottom + Metrics.headerDrop + Metrics.headerClearance
    }

    func followKeyboard(_ note: Notification, hiding: Bool = false) {
        let frame = note.userInfo?[UIResponder.keyboardFrameEndUserInfoKey] as? CGRect
        let duration = note.userInfo?[UIResponder.keyboardAnimationDurationUserInfoKey] as? Double ?? 0.25
        let top = hiding ? nil : frame.map(\.minY)
        withAnimation(.easeOut(duration: duration)) {
            keyboardTop = top
        }
    }
}

private extension MinimalOnboardingViewLayout {
    enum Metrics {
        static let edge: CGFloat = 24
        static let hintGap: CGFloat = 12
        /// The hint's line under the name and a little air above the keys.
        static let hintRoom: CGFloat = hintGap + HintLabel.height + 8
        static let headerClearance: CGFloat = 16
        /// The screen's own top padding in the frames, which the safe area does not cover. Only the logo and Recover
        /// move down by it; the question and the name keep their place.
        static let headerDrop: CGFloat = 21
    }

    var header: some View {
        HStack(alignment: .top) {
            Image(.logoPolkadot)
                .resizable()
                .scaledToFit()
                .frame(width: 100, height: 24, alignment: .leading)
                .foregroundStyle(ink)
            Spacer()
            // kept in place when hidden, so the screen below does not move
            recoverButton
                .opacity(viewModel.canRecover ? 1 : 0)
                .disabled(!viewModel.canRecover)
                .accessibilityHidden(!viewModel.canRecover)
        }
        .padding(.top, 12)
        .offset(y: Metrics.headerDrop)
    }

    var recoverButton: some View {
        Button(action: viewModel.recover) {
            VStack(alignment: .trailing, spacing: 0) {
                Text(.minimalOnboardingRecoverQuestion)
                    .foregroundStyle(ink.opacity(0.6))
                Text(.minimalOnboardingRecoverAction)
                    .font(.custom("Inter-SemiBold", size: 12))
                    .foregroundStyle(ink)
            }
            .font(.custom("Inter-Medium", size: 12))
            .lineSpacing(2)
        }
    }

    var title: some View {
        Text(.minimalOnboardingTitle)
            .font(.custom("Inter-Medium", size: 22))
            .foregroundStyle(ink.opacity(0.6))
            .padding(.bottom, 20)
            .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { questionHeight = $0 }
    }

    var nameBlock: some View {
        let size = nameSize
        return VStack(alignment: .leading, spacing: 0) {
            UsernameTextView(model: viewModel, size: size)
                .overlay(alignment: .bottomLeading) {
                    if viewModel.name.isEmpty {
                        Text(.minimalOnboardingPlaceholder)
                            .font(.system(size: size, weight: .black).width(.expanded))
                            .tracking(-0.03 * size)
                            .foregroundStyle(ink.opacity(0.3))
                            .allowsHitTesting(false)
                    }
                }
                // two lines' height, so the title stays put whether the name takes one or two
                .frame(
                    maxWidth: .infinity,
                    minHeight: 2 * size * UsernameTextView.lineHeight,
                    alignment: .bottomLeading
                )

            HStack(alignment: .center) {
                NumberField(model: viewModel, size: size)
                Spacer()
                Button(action: viewModel.reroll) {
                    RerollIcon()
                        .stroke(ink.opacity(0.55), style: StrokeStyle(lineWidth: 2, lineCap: .round, lineJoin: .round))
                        .frame(width: 28, height: 28)
                        .rotationEffect(.degrees(Double(viewModel.rerollCount) * 90))
                        .animation(.timingCurve(0.2, 0.9, 0.25, 1.25, duration: 0.55), value: viewModel.rerollCount)
                        .frame(width: NameFit.diceSide, height: NameFit.diceSide)
                }
                .accessibilityLabel(Text(.minimalOnboardingReroll))
            }
        }
        .overlay(alignment: .bottomLeading) {
            if let hint = viewModel.hint {
                HintLabel(hint: hint, ink: ink, night: viewModel.line.night)
                    .offset(y: HintLabel.height + Metrics.hintGap)
                    .transition(.opacity)
            }
        }
        .animation(.easeOut(duration: 0.2), value: viewModel.hint)
    }

    /// One sentence for translators; the document names, bold in the catalog, stand out by colour instead.
    var terms: AttributedString {
        var text = AttributedString(localized: .minimalOnboardingTerms)
        for run in text.runs where run.inlinePresentationIntent?.contains(.stronglyEmphasized) == true {
            text[run.range].inlinePresentationIntent = nil
            text[run.range].foregroundColor = ink.opacity(0.85)
        }
        return text
    }

    var footer: some View {
        HStack(alignment: .center, spacing: 16) {
            Text(terms)
                .font(.custom("Inter-Regular", size: 12))
                .foregroundStyle(ink.opacity(0.55))
                .frame(maxWidth: 250, alignment: .leading)

            Spacer(minLength: 0)

            Button {
                guard !viewModel.isCreating else { return }
                Self.dismissKeyboard()
                // a quick tap still shows the press before the account is made
                Task {
                    try? await Task.sleep(for: .milliseconds(120))
                    viewModel.finish()
                }
            } label: {
                if viewModel.isCreating {
                    ProgressView()
                        .tint(paper)
                } else {
                    Image(systemName: "arrow.right")
                        .font(.system(size: 22, weight: .semibold))
                }
            }
            .buttonStyle(ContinueButtonStyle(ink: ink, paper: paper))
            .disabled(!viewModel.canContinue && !viewModel.isCreating)
            .accessibilityLabel(Text(viewModel.isCreating ? .minimalOnboardingCreating : .minimalOnboardingContinue))
        }
        .padding(.top, 24)
    }
}

/// How the check of a typed name goes, under the name; it takes no room, so nothing moves when it comes and goes.
private struct HintLabel: View {
    static let height: CGFloat = 18

    let hint: MinimalOnboardingViewModel.Hint
    let ink: Color
    let night: Bool

    var body: some View {
        HStack(spacing: 6) {
            switch hint.tone {
            case .waiting:
                ProgressView()
                    .controlSize(.mini)
                    .tint(ink.opacity(0.6))
            case .good:
                Text(verbatim: "✓")
            case .quiet,
                 .bad:
                EmptyView()
            }
            Text(hint.text)
        }
        .font(.custom("Inter-Medium", size: 14))
        .foregroundStyle(color)
        .frame(height: Self.height)
        .accessibilityElement(children: .combine)
    }

    private var color: Color {
        switch hint.tone {
        case .good:
            ink
        case .bad:
            night ? Color(red: 1, green: 0.478, blue: 0.478) : Color(red: 0.851, green: 0.212, blue: 0.243)
        case .quiet,
             .waiting:
            ink.opacity(0.6)
        }
    }
}

/// Sinks a little while held, the arrow nudging forward; a disabled one only fades.
private struct ContinueButtonStyle: ButtonStyle {
    let ink: Color
    let paper: Color

    @Environment(\.isEnabled) private var isEnabled

    func makeBody(configuration: Configuration) -> some View {
        let pressed = configuration.isPressed && isEnabled
        let curve = { (duration: Double) in Animation.timingCurve(0.2, 0.8, 0.2, 1, duration: duration) }
        configuration.label
            .foregroundStyle(paper)
            .offset(x: pressed ? 3 : 0)
            .animation(curve(0.25), value: pressed)
            .frame(width: 64, height: 64)
            .background(Circle().fill(ink))
            .scaleEffect(pressed ? 0.92 : 1)
            .animation(curve(0.15), value: pressed)
            .opacity(isEnabled ? 1 : 0.3)
            .animation(.easeOut(duration: 0.2), value: isEnabled)
    }
}
