import Observation
import SwiftUI
import UIKit

/// The two digits after the dot. When a name lands they spin through random numbers, slowing down, and stop on theirs.
///
/// A tap selects both, so typing replaces them. The number is taken when the second digit goes in, on Done, or when the
/// field lets go, and stays within 01 to 99; a field left empty keeps the number it had. The keyboard is the name's,
/// on its digit row, so the screen does not move between the two.
struct NumberField: View {
    let model: MinimalOnboardingViewModel
    let size: CGFloat

    var body: some View {
        HStack(spacing: 0) {
            Text(verbatim: ".")
                .font(.system(size: size, weight: .black).width(.expanded))
                .tracking(-0.03 * size)
                .foregroundStyle(Color(uiColor: model.ink).opacity(0.3))
            DigitsTextField(model: model, size: size)
        }
    }
}

/// The field follows the model itself and keeps its own coordinator, as the name does: SwiftUI does not call
/// `updateUIView` again for it, and does not keep the coordinator that made it.
private struct DigitsTextField: UIViewRepresentable {
    let model: MinimalOnboardingViewModel
    let size: CGFloat

    func makeCoordinator() -> Coordinator {
        Coordinator(model: model)
    }

    func makeUIView(context: Context) -> DigitsUITextField {
        let field = DigitsUITextField()
        field.font = UsernameTextView.font(size: size)
        var attributes = field.defaultTextAttributes
        attributes[.kern] = -0.03 * size
        field.defaultTextAttributes = attributes
        field.keyboardType = .numbersAndPunctuation
        field.returnKeyType = .done
        field.autocorrectionType = .no
        field.spellCheckingType = .no
        field.smartInsertDeleteType = .no
        field.accessibilityLabel = String(localized: .minimalOnboardingNumber)
        // on iOS 26 typing reaches neither the delegate nor `insertText`, so the field is followed through its events
        let coordinator = context.coordinator
        field.coordinator = coordinator
        field.addTarget(coordinator, action: #selector(Coordinator.began), for: .editingDidBegin)
        field.addTarget(coordinator, action: #selector(Coordinator.changed), for: .editingChanged)
        field.addTarget(coordinator, action: #selector(Coordinator.ended), for: .editingDidEnd)
        // a target here makes Done let go of the field
        field.addTarget(coordinator, action: #selector(Coordinator.done), for: .editingDidEndOnExit)
        coordinator.follow(field)
        return field
    }

    func updateUIView(_ field: DigitsUITextField, context _: Context) {
        guard field.font?.pointSize != size else { return }
        field.font = UsernameTextView.font(size: size)
        var attributes = field.defaultTextAttributes
        attributes[.kern] = -0.03 * size
        field.defaultTextAttributes = attributes
    }

    func sizeThatFits(_: ProposedViewSize, uiView _: DigitsUITextField, context _: Context) -> CGSize? {
        let font = UsernameTextView.font(size: size)
        return CGSize(width: Self.widestPair(size: size), height: ceil(font.lineHeight))
    }

    /// Measured once a size: SwiftUI asks for the field's size on every layout pass, each step of the theme line too.
    @MainActor private static var widestPairs: [CGFloat: CGFloat] = [:]

    @MainActor private static func widestPair(size: CGFloat) -> CGFloat {
        if let known = widestPairs[size] {
            return known
        }
        let font = UsernameTextView.font(size: size)
        let widest = (0 ... 9)
            .map { digit in
                NSAttributedString(
                    string: "\(digit)\(digit)",
                    attributes: [.font: font, .kern: -0.03 * size]
                ).size().width
            }
            .max() ?? 0
        widestPairs[size] = ceil(widest)
        return ceil(widest)
    }
}

private extension DigitsTextField {
    @MainActor
    final class Coordinator: NSObject {
        private let model: MinimalOnboardingViewModel
        private var seenLanding: Int
        private var spin: Task<Void, Never>?
        /// What the field held when it was focused: the number changes only if the person changed that.
        private var before: String?

        init(model: MinimalOnboardingViewModel) {
            self.model = model
            seenLanding = model.landings
        }

        /// Redraws the field whenever the number, the name's landing or the theme change.
        func follow(_ field: UITextField) {
            withObservationTracking {
                field.tintColor = model.ink
                field.textColor = model.ink.withAlphaComponent(field.isFirstResponder ? 1 : 0.3)
                if model.landings != seenLanding {
                    seenLanding = model.landings
                    land(in: field)
                } else if spin == nil, !field.isFirstResponder {
                    let text = Self.text(model.digits)
                    if field.text != text {
                        field.text = text
                    }
                } else {
                    _ = model.digits
                }
            } onChange: { [weak self, weak field] in
                Task { @MainActor in
                    guard let self, let field else { return }
                    self.follow(field)
                }
            }
        }

        @objc func began(_ field: UITextField) {
            landSpin(in: field)
            before = field.text
            field.textColor = model.ink
            // after the tap that focused the field has placed its caret
            DispatchQueue.main.async { [weak self, weak field] in
                guard let self, let field, field.isFirstResponder else { return }
                selectAll(in: field)
            }
        }

        @objc func changed(_ field: UITextField) {
            let text = field.text ?? ""
            let digits = String(text.filter { $0.isASCII && $0.isNumber }.prefix(2))
            if digits != text {
                field.text = digits
            }
            if digits.count >= 2 {
                field.resignFirstResponder()
            }
        }

        @objc func done(_: UITextField) {}

        @objc func ended(_ field: UITextField) {
            if field.text != before, let value = Int(field.text ?? "") {
                model.setDigits(value)
            }
            before = nil
            field.textColor = model.ink.withAlphaComponent(0.3)
            field.text = Self.text(model.digits)
        }
    }
}

private extension DigitsTextField.Coordinator {
    /// A name landed: the digits spin down to the new number, or, while the number is being typed, what was typed is
    /// dropped for it.
    func land(in field: UITextField) {
        guard !field.isFirstResponder else {
            field.text = Self.text(model.digits)
            before = field.text
            selectAll(in: field)
            return
        }
        spin?.cancel()
        guard !UIAccessibility.isReduceMotionEnabled else {
            field.text = Self.text(model.digits)
            return
        }
        spin = Task { [weak self, weak field] in
            let clock = ContinuousClock()
            let start = clock.now
            var lastTurn = start - .seconds(1)
            while !Task.isCancelled {
                let progress = (clock.now - start) / .milliseconds(620)
                guard progress < 1 else { break }
                let interval = Duration.milliseconds(Int(40 * (1 + 4 * progress * progress)))
                if clock.now - lastTurn > interval {
                    field?.text = Self.text(Int.random(in: 1 ... 99))
                    lastTurn = clock.now
                }
                try? await Task.sleep(for: .milliseconds(16))
            }
            guard !Task.isCancelled, let self, let field else { return }
            landSpin(in: field)
        }
    }

    func landSpin(in field: UITextField) {
        guard spin != nil else { return }
        spin?.cancel()
        spin = nil
        field.text = Self.text(model.digits)
    }

    func selectAll(in field: UITextField) {
        field.selectedTextRange = field.textRange(from: field.beginningOfDocument, to: field.endOfDocument)
    }

    static func text(_ digits: Int) -> String {
        String(format: "%02d", digits)
    }
}

private final class DigitsUITextField: UITextField {
    var coordinator: DigitsTextField.Coordinator?
}
