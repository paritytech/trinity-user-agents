/// A theme the app can wear: one of the designed themes, or a hue theme, any whole-degree hue by day or by night.
/// The raw value is the designed theme's id, or `h<degrees>` by day and `d<degrees>` by night.
public struct ThemeSelection: RawRepresentable, Codable, CaseIterable, Hashable, Sendable {
    public let rawValue: String

    public init?(rawValue: String) {
        guard Self.allCases.contains(where: { $0.rawValue == rawValue }) || HueThemeKey(rawValue) != nil else {
            return nil
        }
        self.rawValue = rawValue
    }

    private init(designed id: String) {
        rawValue = id
    }

    public static let berlinNight = ThemeSelection(designed: "berlinNight")
    public static let berlinDay = ThemeSelection(designed: "berlinDay")
    public static let lisbon = ThemeSelection(designed: "lisbon")
    public static let malta = ThemeSelection(designed: "malta")
    public static let tokyo = ThemeSelection(designed: "tokyo")

    /// The designed themes.
    public static let allCases: [ThemeSelection] = [.berlinNight, .berlinDay, .lisbon, .malta, .tokyo]

    public static func hue(_ degrees: Int, night: Bool) -> ThemeSelection {
        ThemeSelection(designed: HueThemeKey(degrees: degrees, night: night).rawValue)
    }

    /// The hue in whole degrees, for a hue theme.
    public var hueDegrees: Int? {
        HueThemeKey(rawValue)?.degrees
    }

    public var isNight: Bool {
        HueThemeKey(rawValue)?.night ?? (self == .berlinNight)
    }
}

struct HueThemeKey: Hashable {
    let degrees: Int
    let night: Bool

    init(degrees: Int, night: Bool) {
        self.degrees = ((degrees % 360) + 360) % 360
        self.night = night
    }

    init?(_ rawValue: String) {
        guard
            let prefix = rawValue.first,
            prefix == "h" || prefix == "d",
            let degrees = Int(rawValue.dropFirst()),
            (0 ..< 360).contains(degrees),
            String(degrees) == rawValue.dropFirst()
        else { return nil }

        self.init(degrees: degrees, night: prefix == "d")
    }

    var rawValue: String {
        (night ? "d" : "h") + String(degrees)
    }
}
