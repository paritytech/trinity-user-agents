import DesignSystem
import SwiftUI

/// Shown while a payment waits for the installation's on-chain backup to complete.
struct PaymentsSetupNoticeView: View {
    let onDismiss: () -> Void

    var body: some View {
        TopNoticeCard(onClose: onDismiss) {
            ProgressView()
                .progressViewStyle(.circular)
                .controlSize(.small)
            Text(.paymentsSetupNoticeMessage)
                .typography(.bodyMedium)
                .foregroundStyle(Color.fgPrimary)
                .multilineTextAlignment(.leading)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
    }
}
