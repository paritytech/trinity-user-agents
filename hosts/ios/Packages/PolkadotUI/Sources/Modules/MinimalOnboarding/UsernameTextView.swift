import Observation
import SwiftUI
import UIKit

/// The name, typed in place at display size. Up to ten letters it is one line; a longer one goes onto two at full size,
/// breaking where `UsernameSuggestions.lineBreak` says, and shrinks only when a line is still too wide. The break is a
/// line separator shown between the letters, never part of the name, so the caret keeps its letter across it.
///
/// A name that lands from the dice settles into place: its letters run through random ones and lock
/// left to right, each stand-in no wider than the letter it stands for, so the name keeps its size and its lines.
///
/// The field follows the model itself and keeps its own coordinator: SwiftUI can call `sizeThatFits` and `updateUIView`
/// with a coordinator other than the one that made the field.
struct UsernameTextView: UIViewRepresentable {
    let model: MinimalOnboardingViewModel
    /// The size the name is drawn at when it fits the width; a longer one shrinks from it.
    let size: CGFloat

    static let fullSize: CGFloat = 64
    static let minimumSize: CGFloat = 24
    static let lineHeight: CGFloat = 1.03125

    static func font(size: CGFloat) -> UIFont {
        UIFont.systemFont(ofSize: size, weight: .black, width: .expanded)
    }

    func makeCoordinator() -> Coordinator {
        Coordinator(model: model)
    }

    func makeUIView(context: Context) -> NameTextView {
        let view = NameTextView()
        view.backgroundColor = .clear
        view.isScrollEnabled = false
        view.clipsToBounds = false
        view.textContainerInset = .zero
        view.textContainer.lineFragmentPadding = 0
        view.textContainer.lineBreakMode = .byCharWrapping
        view.autocapitalizationType = .none
        view.autocorrectionType = .no
        view.spellCheckingType = .no
        view.smartQuotesType = .no
        view.smartDashesType = .no
        view.smartInsertDeleteType = .no
        view.keyboardType = .asciiCapable
        view.returnKeyType = .done
        view.accessibilityLabel = "Username"
        view.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        let coordinator = context.coordinator
        view.coordinator = coordinator
        view.onReplace = { view, range, text in coordinator.replace(range, with: text, in: view) }
        coordinator.follow(view)
        return view
    }

    func updateUIView(_ view: NameTextView, context _: Context) {
        guard let coordinator = view.coordinator, coordinator.size != size else { return }
        coordinator.size = size
        coordinator.refit(view)
        view.invalidateIntrinsicContentSize()
    }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView view: NameTextView, context _: Context) -> CGSize? {
        guard let width = proposal.width, width > 0, let coordinator = view.coordinator else { return nil }
        coordinator.width = width
        coordinator.size = size
        coordinator.refit(view)
        let height = view.sizeThatFits(CGSize(width: width, height: .greatestFiniteMagnitude)).height
        return CGSize(width: width, height: height)
    }
}

extension UsernameTextView {
    @MainActor
    final class Coordinator {
        let model: MinimalOnboardingViewModel
        var width: CGFloat = 0
        var size = UsernameTextView.fullSize

        private var shown: Shown?
        private var pendingCaret: Int?
        private var seenLanding: Int
        private var scrambler: FrameTicker?
        /// The last fit, kept: the name is fitted on every layout pass, each step of the theme line too.
        fileprivate var lastFit: (lines: [String], width: CGFloat, size: CGFloat, fitted: CGFloat)?

        fileprivate struct Shown: Equatable {
            let name: String
            let size: CGFloat
            let color: UIColor
        }

        init(model: MinimalOnboardingViewModel) {
            self.model = model
            seenLanding = model.landings
        }

        /// Redraws the field whenever the name or the theme change.
        func follow(_ view: NameTextView) {
            withObservationTracking {
                view.tintColor = model.ink
                if model.landings != seenLanding {
                    seenLanding = model.landings
                    scramble(to: model.name, in: view)
                } else if scrambler == nil {
                    render(model.name, in: view)
                } else {
                    _ = model.name
                }
            } onChange: { [weak self, weak view] in
                Task { @MainActor in
                    guard let self, let view else { return }
                    self.follow(view)
                }
            }
        }

        /// Fits the name on screen to a new width.
        func refit(_ view: UITextView) {
            render(shown?.name ?? model.name, in: view)
        }

        func render(_ name: String, in view: UITextView) {
            let lines = Self.lines(of: name)
            let next = Shown(name: name, size: fittedSize(lines), color: model.ink)
            guard next != shown else { return }

            let caret = pendingCaret ?? (shown?.name == name ? letterIndex(view.selectedRange.location) : name.count)
            let onlyColour = shown.map { $0.name == next.name && $0.size == next.size } ?? false
            shown = next
            pendingCaret = nil

            let text = NSAttributedString(string: lines.joined(separator: "\u{2028}"), attributes: attributes(next))
            let apply = {
                view.attributedText = text
                view.typingAttributes = self.attributes(next)
                if view.isFirstResponder {
                    view.selectedRange = NSRange(location: self.displayIndex(caret), length: 0)
                }
            }
            if onlyColour, !model.line.isDragging {
                UIView.transition(
                    with: view,
                    duration: 0.28,
                    options: [.transitionCrossDissolve, .allowUserInteraction]
                ) {
                    apply()
                }
            } else {
                apply()
            }
            view.invalidateIntrinsicContentSize()
        }
    }
}

private extension UsernameTextView.Coordinator {
    static let alphabet = Array("abcdefghijklmnopqrstuvwxyz")
    static let settleTime: CFTimeInterval = 0.42

    /// Lays the name out first, so its size and its line break are the real name's, then lets its letters settle.
    func scramble(to name: String, in view: UITextView) {
        landScramble()
        shown = nil
        pendingCaret = nil
        render(name, in: view)
        guard let final = shown, !name.isEmpty, !UIAccessibility.isReduceMotionEnabled else { return }

        let font = UsernameTextView.font(size: final.size)
        let widths = Dictionary(uniqueKeysWithValues: Self.alphabet.map {
            ($0, (String($0) as NSString).size(withAttributes: [.font: font]).width)
        })
        let letters = Array(name)
        let pools = letters.map { letter -> [Character] in
            guard let width = widths[letter] else { return [letter] }
            return Self.alphabet.filter { (widths[$0] ?? .infinity) <= width + 0.01 }
        }
        let split = UsernameSuggestions.lineBreak(in: name)
        let start = CACurrentMediaTime()

        let ticker = FrameTicker { [weak self, weak view] now in
            guard let self, let view, let final = shown else { return false }
            let progress = min(1, (now - start) / Self.settleTime)
            guard progress < 1 else {
                landScramble()
                shown = nil
                render(model.name, in: view)
                return false
            }
            let locked = Int(progress * Double(letters.count))
            var face = String(letters[..<locked])
            for index in locked ..< letters.count {
                face.append(pools[index].randomElement() ?? letters[index])
            }
            if let split {
                face.insert("\u{2028}", at: face.index(face.startIndex, offsetBy: split))
            }
            view.attributedText = NSAttributedString(string: face, attributes: attributes(final))
            return true
        }
        scrambler = ticker
        ticker.start()
    }

    func landScramble() {
        scrambler?.stop()
        scrambler = nil
    }

    /// Every edit goes through the name, never straight into the text view, so the break between the lines stays
    /// out of it.
    func replace(_ range: NSRange, with text: String, in view: UITextView) {
        if text.contains("\n") {
            view.resignFirstResponder()
            return
        }
        if scrambler != nil {
            // a name still settling lands first, so the edit is made in the real name
            landScramble()
            shown = nil
            render(model.name, in: view)
        }
        let name = Array(shown?.name ?? model.name)
        var start = letterIndex(range.location)
        let end = letterIndex(NSMaxRange(range))
        if text.isEmpty, start == end {
            start = max(0, start - 1) // a backspace right after the break takes the letter before it
        }
        let room = UsernameSuggestions.maxLength - (name.count - (end - start))
        let inserted = String(MinimalOnboardingViewModel.cleanName(text).prefix(max(0, room)))
        guard text.isEmpty || !inserted.isEmpty else { return }

        let edited = String(name[..<start]) + inserted + String(name[end...])
        pendingCaret = start + inserted.count
        render(edited, in: view)
        model.setName(edited)
    }

    static func lines(of name: String) -> [String] {
        guard let split = UsernameSuggestions.lineBreak(in: name) else { return [name] }
        return [String(name.prefix(split)), String(name.dropFirst(split))]
    }

    var split: Int? { shown.flatMap { UsernameSuggestions.lineBreak(in: $0.name) } }

    func letterIndex(_ displayIndex: Int) -> Int {
        guard let split, displayIndex > split else { return displayIndex }
        return displayIndex - 1
    }

    func displayIndex(_ letterIndex: Int) -> Int {
        guard let split, letterIndex > split else { return letterIndex }
        return letterIndex + 1
    }

    func fittedSize(_ lines: [String]) -> CGFloat {
        guard width > 0 else { return size }
        if let last = lastFit, last.lines == lines, last.width == width, last.size == size {
            return last.fitted
        }
        let fitted = measureFit(lines, full: size)
        lastFit = (lines, width, size, fitted)
        return fitted
    }

    func measureFit(_ lines: [String], full: CGFloat) -> CGFloat {
        let font = UsernameTextView.font(size: full)
        let widest = lines
            .map { ($0 as NSString).size(withAttributes: [.font: font, .kern: -0.03 * full]).width }
            .max() ?? 0
        let room = width - 2
        guard widest > room else { return full }
        return max(UsernameTextView.minimumSize, (room / widest * full * 10).rounded(.down) / 10)
    }

    func attributes(_ shown: Shown) -> [NSAttributedString.Key: Any] {
        let paragraph = NSMutableParagraphStyle()
        paragraph.minimumLineHeight = shown.size * UsernameTextView.lineHeight
        paragraph.maximumLineHeight = shown.size * UsernameTextView.lineHeight
        paragraph.lineBreakMode = .byCharWrapping
        return [
            .font: UsernameTextView.font(size: shown.size),
            .kern: -0.03 * shown.size,
            .foregroundColor: shown.color,
            .paragraphStyle: paragraph
        ]
    }
}
