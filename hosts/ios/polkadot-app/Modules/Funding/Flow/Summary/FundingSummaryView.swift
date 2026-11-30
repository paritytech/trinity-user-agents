import DesignSystem
import PolkadotUI
import SwiftUI
import TrUAPIHost

/// What the chosen provider will charge and pay, before the session is handed
/// to it.
struct FundingSummaryView: View {
    struct Actions {
        let back: () -> Void
        let start: () -> Void
        let showFees: () -> Void
        let showCountry: () -> Void
        let showProviders: () -> Void
    }

    let viewModel: FundingSummaryViewModel
    let actions: Actions

    var body: some View {
        VStack(spacing: DSSpacings.mediumIncreased) {
            FundingScreenHeader(title: viewModel.title, onBack: actions.back)

            VStack(spacing: DSSpacings.small) {
                headline
                feesLink
            }
            .padding(.top, DSSpacings.medium)

            VStack(spacing: DSSpacings.extraSmall) {
                if viewModel.showsCountry {
                    countryRow
                }
                providerRow
                payoutRow
                arrivesRow
            }

            if let problem = viewModel.problem {
                Text(problem)
                    .typography(.bodySmall)
                    .foregroundStyle(.fgError)
                    .multilineTextAlignment(.center)
            }

            Spacer(minLength: 0)

            DSButton(.Common.continue, expands: true, isLoading: viewModel.isStarting, action: actions.start)
                .disabled(!viewModel.hasQuote)
        }
        .fundingScreen()
    }
}

private extension FundingSummaryView {
    /// What the user pays for value in, what they receive for value out.
    @ViewBuilder
    var headline: some View {
        if let figure = viewModel.headline {
            Text(verbatim: figure)
                .typography(.displayLarge)
                .foregroundStyle(.fgPrimary)
                .lineLimit(1)
                .minimumScaleFactor(0.5)
        } else if viewModel.isQuoting {
            SkeletonBar(width: 160, height: 48)
        } else {
            Text(verbatim: "–")
                .typography(.displayLarge)
                .foregroundStyle(.fgTertiary)
        }
    }

    var feesLink: some View {
        Button {
            actions.showFees()
        } label: {
            HStack(spacing: DSSpacings.extraSmall) {
                Text(viewModel.feesCaption)
                    .typography(.bodySmall)
                Image(systemName: "chevron.right")
                    .font(.system(size: 11, weight: .semibold))
            }
            .foregroundStyle(.fgSecondary)
        }
        .buttonStyle(.plain)
        .disabled(!viewModel.hasQuote)
    }

    var countryRow: some View {
        ValueRow(
            title: String(localized: .Funding.summaryCountry),
            action: actions.showCountry,
            value: {
                if let country = viewModel.country {
                    HStack(spacing: DSSpacings.extraSmall) {
                        Text(verbatim: country.flag)
                        Text(verbatim: country.name)
                            .typography(.bodyLargeEmphasized)
                            .foregroundStyle(.fgPrimary)
                    }
                } else {
                    Text(.Funding.summaryCountryChoose)
                        .typography(.bodyLargeEmphasized)
                        .foregroundStyle(.fgPrimary)
                }
            }
        )
    }

    var providerRow: some View {
        ValueRow(
            title: String(localized: .Funding.summaryProvider),
            action: actions.showProviders,
            value: {
                if let brand = viewModel.provider {
                    HStack(spacing: DSSpacings.extraSmall) {
                        DSAvatar(viewModel: brand.avatar, size: .s20)
                        Text(verbatim: brand.name)
                            .typography(.bodyLargeEmphasized)
                            .foregroundStyle(.fgPrimary)
                    }
                } else {
                    SkeletonBar()
                }
            }
        )
    }

    var payoutRow: some View {
        ValueRow(title: viewModel.payoutTitle) {
            if let payout = viewModel.payout {
                Text(verbatim: payout)
                    .typography(.bodyLargeEmphasized)
                    .foregroundStyle(.fgPrimary)
            } else {
                SkeletonBar()
            }
        }
    }

    var arrivesRow: some View {
        VStack(alignment: .trailing, spacing: DSSpacings.extraTiny) {
            ValueRow(title: String(localized: .Funding.summaryArrives)) {
                if let eta = viewModel.eta {
                    Text(verbatim: eta)
                        .typography(.bodyLargeEmphasized)
                        .foregroundStyle(.fgPrimary)
                } else if viewModel.isQuoting {
                    SkeletonBar()
                } else {
                    Text(verbatim: "–")
                        .foregroundStyle(.fgSecondary)
                }
            }
            if let bankRateNote = viewModel.bankRateNote {
                Text(verbatim: bankRateNote)
                    .typography(.captionSmall)
                    .foregroundStyle(.fgSecondary)
            }
        }
    }
}
