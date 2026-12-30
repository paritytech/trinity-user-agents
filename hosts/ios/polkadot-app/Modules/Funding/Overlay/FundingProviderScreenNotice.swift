import DesignSystem
import PolkadotUI
import SwiftUI
import UIKit

/// Tells the user a provider wants to show one of its screens for a session
/// that is not on screen, and opens it on Show.
@MainActor
protocol FundingProviderScreenNoticePresenting: AnyObject {
    /// Shows the notice in place of any other; `onDismiss` runs when the user
    /// closes it without Show.
    func show(brand: FundingProviderBrand, onShow: @escaping () -> Void, onDismiss: @escaping () -> Void)
    func hide()
}

@MainActor
final class FundingProviderScreenNoticePresenter: FundingProviderScreenNoticePresenting {
    private let application: UIApplication
    private var window: TopNoticeWindow?

    init(application: UIApplication) {
        self.application = application
    }

    func show(brand: FundingProviderBrand, onShow: @escaping () -> Void, onDismiss: @escaping () -> Void) {
        guard let windowScene = application.foregroundWindowScene else { return }

        let notice = window ?? TopNoticeWindow(windowScene: windowScene)
        window = notice
        notice.show(FundingProviderScreenNoticeView(
            brand: brand,
            onShow: { [weak self] in
                self?.hide()
                onShow()
            },
            onDismiss: { [weak self] in
                self?.hide()
                onDismiss()
            }
        ))
    }

    func hide() {
        window?.hide()
    }
}

/// The notice, in the style of the app's product update notice.
struct FundingProviderScreenNoticeView: View {
    let brand: FundingProviderBrand
    let onShow: () -> Void
    let onDismiss: () -> Void

    var body: some View {
        TopNoticeCard(onClose: onDismiss) {
            DSAvatar(viewModel: brand.avatar, size: .s28)
            Text(.Funding.providerScreenRequested(provider: brand.name))
                .typography(.bodySmall)
                .foregroundStyle(Color.fgPrimary)
                .lineLimit(2)
                .frame(maxWidth: .infinity, alignment: .leading)
            Button(action: onShow) {
                Text(.Funding.providerScreenShow)
            }
            .buttonStyle(.ds(style: .primary, shape: .pill, size: .small))
        }
    }
}
