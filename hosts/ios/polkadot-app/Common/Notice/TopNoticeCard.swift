import DesignSystem
import SwiftUI

struct TopNoticeCard<Content: View>: View {
    let onClose: () -> Void
    let content: Content

    init(onClose: @escaping () -> Void, @ViewBuilder content: () -> Content) {
        self.onClose = onClose
        self.content = content()
    }

    var body: some View {
        HStack(alignment: .center, spacing: DSSpacings.small) {
            content
            Button(action: onClose) {
                Image(systemName: "xmark")
                    .font(.system(size: 16, weight: .medium))
                    .foregroundStyle(.fgSecondary)
                    .frame(width: 32, height: 32)
                    .contentShape(Rectangle())
            }
            .accessibilityLabel(Text(.Common.close))
        }
        .padding(EdgeInsets(
            top: DSSpacings.extraSmall,
            leading: DSSpacings.small,
            bottom: DSSpacings.extraSmall,
            trailing: DSSpacings.extraSmall
        ))
        .frame(minHeight: 44)
        .background(
            .bgSurfaceContainer,
            in: RoundedRectangle(cornerRadius: DSRadii.medium, style: .continuous)
        )
    }
}
