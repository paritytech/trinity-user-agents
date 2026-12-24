import DesignSystem
import PolkadotUI
import SwiftUI

struct ProductUpdateNoticeView: View {
    private static let iconSize: CGFloat = 24

    let productName: String
    let icon: AnyImageViewModel
    let onUpdate: () -> Void
    let onDismiss: () -> Void

    var body: some View {
        TopNoticeCard(onClose: onDismiss) {
            // A UIImageView takes its loaded image's size, so the image is processed to the frame it fills.
            AsyncImageView(
                viewModel: icon,
                settings: ImageViewModelSettings(
                    targetSize: CGSize(width: Self.iconSize, height: Self.iconSize),
                    cornerRadius: DSRadii.extraSmall
                )
            )
            .frame(width: Self.iconSize, height: Self.iconSize)
            .clipShape(RoundedRectangle(cornerRadius: DSRadii.extraSmall, style: .continuous))
            Text(.Products.updateNoticeMessage(product: productName))
                .typography(.bodySmall)
                .foregroundStyle(Color.fgPrimary)
                .lineLimit(2)
                .frame(maxWidth: .infinity, alignment: .leading)
            Button(action: onUpdate) {
                Text(.Products.updateNoticeAction)
            }
            .buttonStyle(.ds(style: .primary, shape: .pill, size: .small))
        }
    }
}
