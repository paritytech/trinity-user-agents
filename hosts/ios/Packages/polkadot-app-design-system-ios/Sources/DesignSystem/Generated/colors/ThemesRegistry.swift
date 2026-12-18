import Foundation

public enum ThemesRegistry {
    public static let factories: [ThemeSelection: () -> Theme] = [
        .berlinNight: BerlinNightTheme.init,
        .berlinDay: BerlinDayTheme.init
    ]

    public static let `default`: ThemeSelection = .berlinNight

    /// Every color the app resolves asks for its theme, so a theme is built once and kept.
    public static func makeTheme(_ selection: ThemeSelection) -> Theme {
        cache.theme(for: selection) {
            if let key = HueThemeKey(selection.rawValue) {
                return HueTheme(key: key)
            }
            if let designed = HueTheme(designed: selection.rawValue) {
                return designed
            }
            return (factories[selection] ?? BerlinNightTheme.init)()
        }
    }

    private static let cache = ThemeCache()
}

private final class ThemeCache: @unchecked Sendable {
    private let lock = NSLock()
    private var themes: [ThemeSelection: Theme] = [:]

    func theme(for selection: ThemeSelection, make: () -> Theme) -> Theme {
        lock.lock()
        defer { lock.unlock() }

        if let theme = themes[selection] {
            return theme
        }
        let theme = make()
        themes[selection] = theme
        return theme
    }
}
