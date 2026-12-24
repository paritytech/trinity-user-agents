import SwiftUI

/// The bar's glass: `DSDockletGlass` in the bar's outline without the notch. The container's clip cuts the notch.
/// Under a rotated ancestor Liquid Glass evaluates its shape in an enlarged rect, so a notch in the glass shape
/// would land in the wrong place.
struct DSTabBarBarMaterial: View {
    var body: some View {
        DSDockletGlass(shape: RoundedRectangle(cornerRadius: DSTabBarStyle.cornerRadius, style: .continuous))
    }
}

/// The centre control's glass: before iOS 26, the variable blur under `DSTabBarStyle.Palette.glassFill`, which
/// gives way to the open fill in dark themes as the panel opens; on iOS 26 and later, `DSDockletGlass` in the
/// morph shape.
struct DSTabBarCenterMaterial: View {
    /// 0 for the closed button, 1 for the open panel.
    let openBlend: CGFloat
    @Environment(\.colorScheme) private var colorScheme

    var body: some View {
        if #available(iOS 26, *) {
            DSDockletGlass(shape: DSTabBarMorphShape())
        } else {
            DSTabBarVariableBlur(
                intensity: isDark ? DSTabBarStyle.centerBlurIntensity : DSTabBarStyle.centerBlurIntensityLight
            )
            .overlay {
                DSTabBarStyle.Palette.glassFill.opacity(1 - openBlend)

                if isDark {
                    Rectangle()
                        .fill(DSTabBarStyle.Palette.centerOpenFill)
                        .opacity(openBlend)
                }
            }
        }
    }

    private var isDark: Bool { colorScheme == .dark }
}

/// The scrim behind the bar while the centre panel is open. The caller fades it with the panel's progress.
public struct DSTabBarDimLayer: View {
    public init() {}

    public var body: some View {
        DSTabBarVariableBlur(intensity: blurIntensity)
            .overlay(DSTabBarStyle.Palette.dimWash)
    }

    private var blurIntensity: Double {
        if #available(iOS 26, *) {
            DSTabBarStyle.dimBlurIntensityGlass
        } else {
            DSTabBarStyle.dimBlurIntensity
        }
    }
}
