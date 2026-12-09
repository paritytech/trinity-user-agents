import DesignSystem
import PolkadotUI
import SwiftUI
import TrUAPIHost

struct StackNoticeView: View {
    let notice: StackNotice
    let onClose: () -> Void

    var body: some View {
        HStack(alignment: .center, spacing: DSSpacings.small) {
            Text(message)
                .typography(.bodySmall)
                .foregroundStyle(Color.fgPrimary)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
            Button(action: onClose) {
                Image(systemName: "xmark")
                    .font(.system(size: 16, weight: .medium))
                    .foregroundStyle(Color.fgSecondary)
                    .frame(width: 32, height: 32)
                    .contentShape(Rectangle())
            }
            .accessibilityLabel(Text(.Common.close))
        }
        .padding(EdgeInsets(
            top: DSSpacings.extraSmall,
            leading: DSSpacings.small,
            bottom: DSSpacings.extraSmall,
            trailing: DSSpacings.extraSmall
        ))
        .frame(minHeight: 44)
        .background(
            Color.bgSurfaceContainer,
            in: RoundedRectangle(cornerRadius: DSRadii.medium, style: .continuous)
        )
    }
}

private extension StackNoticeView {
    var message: LocalizedStringResource {
        switch notice {
        case .expired:
            .stackNoticeExpired
        case .restartRequired:
            .stackNoticeRestartRequired
        case let .chainsOutOfService(chains):
            .stackNoticeChainsOutOfService(chains: chains.formatted(.list(type: .and)))
        case .misconfigured:
            .stackNoticeMisconfigured
        case .stale:
            .stackNoticeStale
        }
    }
}
