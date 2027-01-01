import DesignSystem
import SwiftUI

/// The Docklet's glass in the given shape. The caller clips it: the blur fills the whole frame, and before
/// iOS 26 so does the fill.
struct DSDockletGlass<GlassShape: Shape>: View {
    let shape: GlassShape
    @Environment(\.colorScheme) private var colorScheme

    var body: some View {
        if #available(iOS 26, *) {
            ZStack {
                DSTabBarVariableBlur(
                    intensity: isDark ? DSTabBarStyle.glassFrostIntensity : DSTabBarStyle.glassFrostIntensityLight
                )
                Color.clear.glassEffect(.clear, in: shape)
                shape.fill(Color.bgSurfaceMain.opacity(DSTabBarStyle.glassFillOpacity))
            }
        } else {
            DSTabBarVariableBlur(
                intensity: isDark ? DSTabBarStyle.barBlurIntensity : DSTabBarStyle.barBlurIntensityLight
            )
            .overlay { DSTabBarStyle.Palette.glassFill }
        }
    }
}

private extension DSDockletGlass {
    var isDark: Bool { colorScheme == .dark }
}
