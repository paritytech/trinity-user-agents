import DesignSystem
import PolkadotUI
import SwiftUI

/// Asks before cancelling: a deposit the user may already have paid, or a
/// session the provider is working on.
struct FundingCancelConfirmView: View {
    struct Actions {
        let back: () -> Void
        let requestCancel: () -> Void
    }

    let viewModel: FundingCancelConfirmViewModel
    let actions: Actions

    var body: some View {
        VStack(spacing: DSSpacings.medium) {
            FundingScreenHeader(title: "", onBack: actions.back)

            Text(viewModel.title)
                .typography(.headlineMedium)
                .foregroundStyle(.fgPrimary)
            Text(viewModel.message)
                .typography(.bodyMedium)
                .foregroundStyle(.fgPrimary)
                .multilineTextAlignment(.center)

            Spacer(minLength: 0)

            DSButton(
                .Common.cancel,
                style: .destructive,
                expands: true,
                isLoading: viewModel.isCancelling,
                action: actions.requestCancel
            )
            DSButton(.Funding.cancelKeep, expands: true, action: actions.back)
        }
        .fundingScreen()
    }
}
