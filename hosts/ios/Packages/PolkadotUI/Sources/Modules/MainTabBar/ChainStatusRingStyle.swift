import SwiftUI
import DesignSystem

/// The single place that says how an indication is drawn. A normal chain is monochrome — a filled
/// `.fgPrimary` disc with the icon knocked out — so anything muted on the strip reads as a chain
/// the app cannot reach.
enum ChainStatusRingStyle {
    static func isFilled(for indication: ChainStatusIndication) -> Bool {
        indication == .normal
    }

    /// How severe an outage arc looks. Split from the colour because a `Color` backed by a
    /// dynamic asset is not comparable — every access is a new instance — so the banding
    /// decision has to be its own value to be testable.
    enum ArcBand: Equatable {
        /// Red, under a quarter of the window's blocks.
        case critical
        /// Amber, under half.
        case degraded
        /// Green, under three quarters.
        case fair
        /// Monochrome. The ring pre-announces the healthy state before it fills at `5/6`.
        case nearNormal
    }

    static func arcBand(forLiveness liveness: Double) -> ArcBand {
        if liveness < 0.25 {
            .critical
        } else if liveness < 0.5 {
            .degraded
        } else if liveness < 0.75 {
            .fair
        } else {
            .nearNormal
        }
    }

    static func arcColor(for indication: ChainStatusIndication, palette: ChainStatusRingPalette) -> Color {
        switch indication {
        case .normal:
            palette.primary
        case let .outage(liveness):
            color(for: arcBand(forLiveness: liveness), palette: palette)
        case .dead:
            palette.tertiary
        }
    }

    private static func color(for band: ArcBand, palette: ChainStatusRingPalette) -> Color {
        switch band {
        case .critical:
            .bgStatusError
        case .degraded:
            .bgStatusWarning
        case .fair:
            .bgStatusSuccess
        case .nearNormal:
            palette.primary
        }
    }

    static func trackColor(for indication: ChainStatusIndication, palette: ChainStatusRingPalette) -> Color {
        switch indication {
        case .normal:
            palette.primary.opacity(0.2)
        case .outage:
            palette.primary.opacity(0.2)
        case .dead:
            palette.tertiary
        }
    }

    static func iconColor(for indication: ChainStatusIndication, palette: ChainStatusRingPalette) -> Color {
        switch indication {
        case .normal:
            palette.surface
        case .outage:
            palette.tertiary
        case .dead:
            palette.tertiary
        }
    }
}

/// The neutral colours a ring is drawn in. The status strip draws over any page, so its rings take the monochrome
/// palette, which follows the light or dark context the strip gets from the page. Everywhere else rings follow the
/// app theme.
struct ChainStatusRingPalette: Hashable {
    let primary: Color
    let tertiary: Color
    let surface: Color

    static let themed = ChainStatusRingPalette(primary: .fgPrimary, tertiary: .fgTertiary, surface: .bgSurfaceMain)

    static let monochrome = ChainStatusRingPalette(
        primary: .monochrome(.fgPrimary),
        tertiary: .monochrome(.fgTertiary),
        surface: .monochrome(.bgSurfaceMain)
    )
}
