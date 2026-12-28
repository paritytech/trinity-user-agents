import DesignSystem
import SwiftUI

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
