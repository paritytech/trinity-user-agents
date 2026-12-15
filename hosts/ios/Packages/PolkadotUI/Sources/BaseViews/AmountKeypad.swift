import DesignSystem
import SwiftUI

/// Digits, a decimal point and delete, editing an amount typed as text with
/// at most `maximumIntegerDigits` before the point and
/// `maximumFractionDigits` after it. With no fraction digits the point key
/// is left out.
///
/// The text always takes "." as its decimal point, so callers parse it
/// without a locale; only the key shows the locale's separator.
public struct AmountKeypad: View {
    public enum Key: Hashable {
        case digit(String)
        case point
        case delete
    }

    public static let defaultMaximumIntegerDigits = 7
    public static let defaultMaximumFractionDigits = 2

    @Binding private var text: String
    private let maximumIntegerDigits: Int
    private let maximumFractionDigits: Int

    private static let keys: [[Key]] = [
        [.digit("1"), .digit("2"), .digit("3")],
        [.digit("4"), .digit("5"), .digit("6")],
        [.digit("7"), .digit("8"), .digit("9")],
        [.point, .digit("0"), .delete]
    ]

    public init(
        text: Binding<String>,
        maximumIntegerDigits: Int = defaultMaximumIntegerDigits,
        maximumFractionDigits: Int = defaultMaximumFractionDigits
    ) {
        _text = text
        self.maximumIntegerDigits = maximumIntegerDigits
        self.maximumFractionDigits = maximumFractionDigits
    }

    public var body: some View {
        VStack(spacing: DSSpacings.small) {
            ForEach(Self.keys.indices, id: \.self) { row in
                HStack(spacing: DSSpacings.small) {
                    ForEach(Self.keys[row], id: \.self) { key in
                        if key == .point, maximumFractionDigits == 0 {
                            Color.clear.frame(maxWidth: .infinity, maxHeight: Self.keyHeight)
                        } else {
                            keyButton(key)
                        }
                    }
                }
            }
        }
    }

    public static func apply(
        _ key: Key,
        to text: String,
        maximumIntegerDigits: Int = defaultMaximumIntegerDigits,
        maximumFractionDigits: Int = defaultMaximumFractionDigits
    ) -> String {
        switch key {
        case .delete:
            return String(text.dropLast())
        case .point:
            guard !text.contains("."), maximumFractionDigits > 0 else { return text }
            return (text.isEmpty ? "0" : text) + "."
        case let .digit(digit):
            let parts = text.split(separator: ".", omittingEmptySubsequences: false)
            if parts.count == 2 {
                return parts[1].count < maximumFractionDigits ? text + digit : text
            }
            if text == "0" { return digit }
            return text.count < maximumIntegerDigits ? text + digit : text
        }
    }
}

private extension AmountKeypad {
    static let keyHeight: CGFloat = 48

    func keyButton(_ key: Key) -> some View {
        Button {
            text = Self.apply(
                key,
                to: text,
                maximumIntegerDigits: maximumIntegerDigits,
                maximumFractionDigits: maximumFractionDigits
            )
        } label: {
            label(for: key)
                .frame(maxWidth: .infinity)
                .frame(height: Self.keyHeight)
                .background(.bgSurfaceContainer, in: Capsule())
        }
        .buttonStyle(.plain)
    }

    @ViewBuilder
    func label(for key: Key) -> some View {
        switch key {
        case let .digit(digit):
            Text(verbatim: digit)
                .typography(.titleLarge)
                .foregroundStyle(.fgPrimary)
        case .point:
            Text(verbatim: Locale.current.decimalSeparator ?? ".")
                .typography(.titleLarge)
                .foregroundStyle(.fgPrimary)
        case .delete:
            Image(systemName: "delete.left")
                .font(.system(size: 18, weight: .medium))
                .foregroundStyle(.fgPrimary)
        }
    }
}
