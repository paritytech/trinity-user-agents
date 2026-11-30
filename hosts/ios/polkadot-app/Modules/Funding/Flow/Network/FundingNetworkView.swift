import DesignSystem
import PolkadotUI
import SwiftUI

/// The networks the providers' crypto routes name, each closed to amounts
/// below the lowest minimum a provider has refused with there.
struct FundingNetworkView: View {
    struct Actions {
        let back: () -> Void
        let chooseNetwork: (String) -> Void
    }

    let viewModel: FundingNetworkViewModel
    let actions: Actions

    var body: some View {
        VStack(spacing: DSSpacings.medium) {
            FundingScreenHeader(title: String(localized: .Funding.networkTitle), onBack: actions.back)

            if viewModel.rows.isEmpty {
                Text(.Funding.errorNoProvider)
                    .typography(.bodyMedium)
                    .foregroundStyle(.fgSecondary)
                    .padding(.top, DSSpacings.large)
            }

            ScrollView {
                VStack(spacing: DSSpacings.small) {
                    ForEach(viewModel.rows) { network in
                        row(network)
                    }
                }
            }
        }
        .fundingScreen()
    }

    private func row(_ network: FundingNetworkViewModel.Row) -> some View {
        let minimum = network.minimum

        return DisclosureListRow(title: network.mark.name, subtitle: minimum, isEnabled: minimum == nil) {
            DSAvatar(viewModel: network.mark.avatar, size: .s40)
        } onTap: {
            actions.chooseNetwork(network.id)
        }
        .fundingTile(isEnabled: minimum == nil)
    }
}

extension View {
    /// The tile a selectable funding row sits on: filled while it can be
    /// chosen, outlined when it is closed.
    func fundingTile(isEnabled: Bool) -> some View {
        padding(.horizontal, DSSpacings.medium)
            .frame(minHeight: 60)
            .background(
                isEnabled ? Color.bgSurfaceNested : Color.clear,
                in: RoundedRectangle(cornerRadius: DSRadii.large)
            )
            .overlay {
                if !isEnabled {
                    RoundedRectangle(cornerRadius: DSRadii.large).stroke(Color.strokePrimary)
                }
            }
    }
}
