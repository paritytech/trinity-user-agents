import SwiftUI
import DesignSystem

public struct NetworksPopoverView: View {
    private let summary: NetworksSummary

    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    public init(summary: NetworksSummary) {
        self.summary = summary
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: DSSpacings.extraTiny) {
            Text(.Common.networksTitle)
                .typography(.titleTiny)
                .foregroundStyle(.fgSecondary)
                .accessibilityAddTraits(.isHeader)

            VStack(spacing: DSSpacings.zero) {
                ForEach(summary.networksWorstFirst) { network in
                    NetworkRowView(network: network)
                }
            }
        }
        .padding(.horizontal, DSSpacings.mediumIncreased)
        .padding(.vertical, DSSpacings.medium)
        .frame(width: 260, alignment: .leading)
        .animation(reduceMotion ? nil : .spring(response: 0.5, dampingFraction: 1), value: summary)
    }
}

private struct NetworkRowView: View {
    let network: NetworksSummary.Network

    var body: some View {
        HStack(alignment: .top, spacing: DSSpacings.zero) {
            icon
                .padding(.trailing, DSSpacings.smallIncreased)

            texts
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.trailing, DSSpacings.extraMedium)

            SignalBarsView(condition: network.condition)
                .frame(height: Self.nameLineHeight)
        }
        .padding(.vertical, DSSpacings.extraSmall)
        .frame(minHeight: 32)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(verbatim: network.title))
        .accessibilityValue(Text(verbatim: accessibilityValue))
    }
}

private extension NetworkRowView {
    static let nameLineHeight = TypographyStyle.bodyMedium.resolvedSpec.lineHeight

    var icon: some View {
        Image(network.icon.imageResource)
            .resizable()
            .scaledToFit()
            .foregroundStyle(network.condition.color(fine: .fgSecondary))
            .frame(width: 16, height: 16)
            .frame(height: Self.nameLineHeight)
    }

    var texts: some View {
        VStack(alignment: .leading, spacing: DSSpacings.zero) {
            Text(verbatim: network.title)
                .typography(.bodyMedium)
                .lineLimit(1)

            if let note = network.note {
                Text(verbatim: note)
                    .typography(.bodySmall)
                    .fixedSize(horizontal: false, vertical: true)
                    .transition(.opacity)
            }
        }
        .foregroundStyle(network.condition.textColor)
    }

    var accessibilityValue: String {
        [network.condition.title, network.note]
            .compactMap { $0 }
            .joined(separator: ", ")
    }
}

private extension NetworkCondition {
    var textColor: Color {
        switch self {
        case .fine,
             .connecting:
            .fgPrimary
        case .slow:
            readableColor(fallback: .fgWarning)
        case .offline:
            readableColor(fallback: .fgError)
        }
    }

    /// The status colours are too weak for small text, so they are mixed toward the primary colour.
    func readableColor(fallback: Color) -> Color {
        guard #available(iOS 18.0, *) else {
            return fallback
        }

        return color(fine: .fgPrimary).mix(with: .fgPrimary, by: 0.5)
    }
}

#if DEBUG
    #Preview {
        VStack(spacing: DSSpacings.large) {
            NetworksPopoverView(summary: .preview())
            NetworksPopoverView(summary: .preview([.assetHub: .slow, .statementStore: .offline]))
            NetworksPopoverView(summary: .preview([.bulletin: .connecting]))
        }
    }
#endif
