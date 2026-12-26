import DesignSystem
import SwiftUI
import TrUAPIHost

struct StackNoticeView: View {
    let message: LocalizedStringResource
    let onClose: () -> Void

    var body: some View {
        TopNoticeCard(onClose: onClose) {
            Text(message)
                .typography(.bodySmall)
                .foregroundStyle(.fgPrimary)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
    }
}

extension StackNotice {
    var message: LocalizedStringResource {
        switch self {
        case .expired:
            .Stack.noticeExpired
        case .restartRequired:
            .Stack.noticeRestartRequired
        case let .chainsOutOfService(chains):
            .Stack.noticeChainsOutOfService(chains: chains.formatted(.list(type: .and)))
        case .misconfigured:
            .Stack.noticeMisconfigured
        case .stale:
            .Stack.noticeStale
        }
    }
}
