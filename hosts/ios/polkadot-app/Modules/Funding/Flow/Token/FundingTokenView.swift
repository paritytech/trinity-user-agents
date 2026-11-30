import DesignSystem
import PolkadotUI
import SwiftUI

/// The tokens the providers take on the chosen network.
struct FundingTokenView: View {
    struct Actions {
        let back: () -> Void
        let chooseToken: (String) -> Void
    }

    let viewModel: FundingTokenViewModel
    let actions: Actions

    var body: some View {
        VStack(spacing: DSSpacings.medium) {
            FundingScreenHeader(title: String(localized: .Funding.tokenTitle), onBack: actions.back)

            if let network = viewModel.network {
                HStack {
                    Text(.Funding.tokenNetworkSelected)
                        .typography(.captionMedium)
                        .foregroundStyle(.fgSecondary)
                    Spacer()
                    Text(verbatim: network.name)
                        .typography(.captionMedium)
                        .foregroundStyle(.fgPrimary)
                    DSAvatar(viewModel: network.avatar, size: .s20)
                }
                .padding(.horizontal, DSSpacings.smallIncreased)
                .frame(height: 32)
                .background(.bgSurfaceMain, in: Capsule())
            }

            ScrollView {
                VStack(spacing: DSSpacings.small) {
                    ForEach(viewModel.tokens) { token in
                        DisclosureListRow(title: token.name) {
                            DSAvatar(viewModel: token.avatar, size: .s40)
                        } onTap: {
                            actions.chooseToken(token.id)
                        }
                        .fundingTile(isEnabled: true)
                    }
                }
            }
        }
        .fundingScreen()
    }
}
