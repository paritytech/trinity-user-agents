import DesignSystem
import SwiftUI
import UIKit

public extension UIColor {
    /// `token` from Berlin Day in a light context and Berlin Night in a dark one, whatever the app theme. Content
    /// over the Top bar's scroll edge effect gets its light or dark context from the page under it.
    static func monochrome(_ token: ThemeColor) -> UIColor {
        UIColor { traits in
            let theme = traits.userInterfaceStyle == .dark ? MonochromeThemes.dark : MonochromeThemes.light
            return theme.colors.color(token)
        }
    }
}

private enum MonochromeThemes {
    static let light = ThemesRegistry.makeTheme(.berlinDay)
    static let dark = ThemesRegistry.makeTheme(.berlinNight)
}

public extension Color {
    static func monochrome(_ token: ThemeColor) -> Color {
        Color(uiColor: .monochrome(token))
    }
}
