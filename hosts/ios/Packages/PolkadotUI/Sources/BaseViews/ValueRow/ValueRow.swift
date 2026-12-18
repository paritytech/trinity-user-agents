import DesignSystem
import SwiftUI

/// A label on the leading edge and its value on the trailing one. With an
/// action the whole row is tappable and ends in a chevron.
public struct ValueRow<Value: View>: View {
    private let title: String
    private let action: (() -> Void)?
    private let value: Value

    public init(title: String, action: (() -> Void)? = nil, @ViewBuilder value: () -> Value) {
        self.title = title
        self.action = action
        self.value = value()
    }

    public var body: some View {
        if let action {
            Button(action: action) {
                row(showsChevron: true)
            }
            .buttonStyle(.plain)
        } else {
            row(showsChevron: false)
        }
    }
}

private extension ValueRow {
    func row(showsChevron: Bool) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: DSSpacings.small) {
            Text(title)
                .typography(.bodyLarge)
                .foregroundStyle(.fgSecondary)
            Spacer(minLength: DSSpacings.small)
            value
            if showsChevron {
                Image(systemName: "chevron.right")
                    .font(.system(size: 13, weight: .semibold))
                    .foregroundStyle(.fgPrimary)
            }
        }
        .padding(.vertical, DSSpacings.small)
        .contentShape(Rectangle())
    }
}

/// A value row whose value the user can copy. The row puts `text` on the
/// pasteboard and calls `onCopy`, so the screen can say it was copied.
public struct CopyValueRow: View {
    private let title: String
    private let text: String
    private let shown: String?
    private let truncatesMiddle: Bool
    private let onCopy: () -> Void

    /// - Parameters:
    ///   - shown: drawn in place of `text`, such as a shortened address; the
    ///     copy is still the whole `text`.
    ///   - truncatesMiddle: one line, cut in the middle, for an id read in
    ///     full only once copied.
    public init(
        title: String,
        text: String,
        shown: String? = nil,
        truncatesMiddle: Bool = false,
        onCopy: @escaping () -> Void
    ) {
        self.title = title
        self.text = text
        self.shown = shown
        self.truncatesMiddle = truncatesMiddle
        self.onCopy = onCopy
    }

    public var body: some View {
        ValueRow(title: title) {
            HStack(spacing: DSSpacings.small) {
                Text(verbatim: shown ?? text)
                    .typography(.bodyLargeEmphasized)
                    .foregroundStyle(.fgPrimary)
                    .multilineTextAlignment(.trailing)
                    .lineLimit(truncatesMiddle ? 1 : nil)
                    .truncationMode(.middle)
                Button {
                    UIPasteboard.general.string = text
                    onCopy()
                } label: {
                    Image(systemName: "doc.on.doc")
                        .foregroundStyle(.fgPrimary)
                }
                .buttonStyle(.plain)
            }
        }
    }
}
