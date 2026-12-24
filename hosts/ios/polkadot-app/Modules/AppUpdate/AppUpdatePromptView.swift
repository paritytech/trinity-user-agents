import DesignSystem
import PolkadotUI
import SwiftUI

struct AppUpdatePromptView: View {
    let prompt: AppUpdatePrompt
    let onUpdate: (URL) -> Void
    let onLater: () -> Void

    var body: some View {
        switch prompt {
        case let .required(updateUrl):
            required(updateUrl: updateUrl)
        case let .recommended(_, updateUrl):
            recommended(updateUrl: updateUrl)
        case .none:
            EmptyView()
        }
    }
}

private extension AppUpdatePromptView {
    func required(updateUrl: URL?) -> some View {
        VStack(spacing: DSSpacings.large) {
            Spacer()

            Image(systemName: "arrow.down.circle")
                .font(.system(size: 64, weight: .light))
                .foregroundStyle(Color.fgSecondary)
                .accessibilityHidden(true)

            VStack(spacing: DSSpacings.small) {
                title(.Common.appUpdateRequiredTitle)
                message(.Common.appUpdateRequiredMessage)
            }

            Spacer()

            if let updateUrl {
                DSButton(.Common.update, size: .mediumIncreased, expands: true) { onUpdate(updateUrl) }
            }
        }
        .padding(DSSpacings.large)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Color.bgSurfaceMain.ignoresSafeArea())
    }

    func recommended(updateUrl: URL?) -> some View {
        ZStack(alignment: .bottom) {
            Color.bgSurfaceOverlay
                .ignoresSafeArea()
                .onTapGesture(perform: onLater)

            BottomSheetBaseView {
                VStack(spacing: DSSpacings.large) {
                    VStack(spacing: DSSpacings.small) {
                        title(.Common.appUpdateAvailableTitle)
                        message(.Common.appUpdateAvailableMessage)
                    }

                    VStack(spacing: DSSpacings.small) {
                        if let updateUrl {
                            DSButton(.Common.update, size: .mediumIncreased, expands: true) { onUpdate(updateUrl) }
                        }
                        DSButton(
                            .Common.appUpdateLater,
                            style: .ghost,
                            size: .mediumIncreased,
                            expands: true,
                            action: onLater
                        )
                    }
                }
            }
        }
    }

    func title(_ resource: LocalizedStringResource) -> some View {
        Text(resource)
            .typography(.headlineSmall)
            .foregroundStyle(Color.fgPrimary)
            .multilineTextAlignment(.center)
            .accessibilityAddTraits(.isHeader)
    }

    func message(_ resource: LocalizedStringResource) -> some View {
        Text(resource)
            .typography(.paragraphLarge)
            .foregroundStyle(Color.fgSecondary)
            .multilineTextAlignment(.center)
    }
}

#if DEBUG
    #Preview("Required") {
        AppUpdatePromptView(
            prompt: .required(updateUrl: URL(string: "https://example.com")),
            onUpdate: { _ in },
            onLater: {}
        )
    }

    #Preview("Recommended") {
        AppUpdatePromptView(
            prompt: .recommended(latestBuild: 1_121, updateUrl: URL(string: "https://example.com")),
            onUpdate: { _ in },
            onLater: {}
        )
    }
#endif
