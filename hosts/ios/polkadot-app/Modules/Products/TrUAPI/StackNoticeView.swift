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
            .Stack.noticeExpired
        case .restartRequired:
            .Stack.noticeRestartRequired
        case let .chainsOutOfService(chains):
            .Stack.noticeChainsOutOfService(chains: chains.formatted(.list(type: .and)))
        case .dubOutOfService:
            .Stack.noticeDubOutOfService
        case .misconfigured:
            .Stack.noticeMisconfigured
        case .stale:
            .Stack.noticeStale
        }
    }
}
