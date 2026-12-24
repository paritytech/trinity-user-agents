import DesignSystem
import PolkadotUI
import SwiftUI

/// The frame the host draws a Pocket card in, on the Wallet tab and in the
/// approval sheet alike, so a face is authored against one size.
enum PocketCardSize {
    static let height: CGFloat = 234
    static let cornerRadius: CGFloat = 24
    /// The 16 pt Android's Pocket also leaves, so a product page lines up
    /// under an opened card on both.
    static let sideMargin = DSSpacings.mediumIncreased
}

/// One product-backed card, drawn from the face the product supplied.
///
/// The host owns the frame, the ground it sits on and the corner radius; the
/// product owns everything inside.
struct PocketProductCardView: View {
    let title: String
    let face: CustomMessageWidgetNode?
    /// How the images inside the face are read. Required rather than
    /// defaulted: a caller that leaves it out draws the face with blank space
    /// where its images are, and nothing about the card says so.
    let resolveImage: WidgetImageResolver?
    var onAction: WidgetActionHandler?
    /// Draws the face's Materials nodes. Without one they draw Plain.
    var materialsDrawer: WidgetMaterialsDrawer?

    var body: some View {
        ZStack(alignment: .topLeading) {
            RoundedRectangle(cornerRadius: PocketCardSize.cornerRadius)
                .fill(Color(.bgSurfaceContainer))

            if let face {
                // The face is authored against the whole card, so it is handed
                // the full frame: its own modifiers decide where things sit,
                // and a centring container here would override them.
                CustomMessageWidgetView(
                    node: face,
                    onAction: onAction,
                    resolveImage: resolveImage,
                    materialsDrawer: materialsDrawer
                )
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            } else {
                // A card whose product has not drawn yet keeps its place rather
                // than collapsing the layout around it, and says it is still
                // coming: a title on its own reads as the card the product meant
                // to draw.
                VStack(alignment: .leading, spacing: 12) {
                    Text(title)
                        .textStyle(.headline16Medium())
                        .foregroundStyle(Color(.fgSecondary))
                    ProgressView()
                }
                .padding(16)
            }
        }
        .frame(maxWidth: .infinity)
        .frame(height: PocketCardSize.height)
        .clipShape(RoundedRectangle(cornerRadius: PocketCardSize.cornerRadius))
        .widgetLiftedSurfacesOverlay()
        .accessibilityElement(children: .contain)
        .accessibilityLabel(title)
        // The Pocket RFC promises products Berlin Night whatever theme the
        // user picked. It is a dark theme, and text fields and spinners follow
        // dark mode rather than the theme.
        .environment(\.appTheme, .berlinNight)
        .environment(\.colorScheme, .dark)
    }
}
