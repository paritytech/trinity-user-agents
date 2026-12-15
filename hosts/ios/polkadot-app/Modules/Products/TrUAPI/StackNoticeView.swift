import DesignSystem
import PolkadotUI
import SwiftUI
import TrUAPIHost

struct StackNoticeView: View {
    let notice: StackNotice
    let onClose: () -> Void

    var body: some View {
        TopNoticeCard(onClose: onClose) {
            Text(message)
                .typography(.bodySmall)
                .foregroundStyle(Color.fgPrimary)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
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
        case .dubOutOfService:
            .stackNoticeDubOutOfService
        case .misconfigured:
            .stackNoticeMisconfigured
        case .stale:
            .stackNoticeStale
        }
    }
}
