import DesignSystem
import SwiftUI
import UIKit

/// A theme picked as a place on the theme line: a hue by day or by night, or no tint in the middle (Berlin).
/// A light hue that lands close to a designed theme takes that theme.
@MainActor
@Observable
public final class DSThemeLineModel {
    /// Follows the knob while it is dragged.
    public private(set) var theme: ThemeSelection
    /// Changes only once the knob comes to rest.
    public private(set) var settledTheme: ThemeSelection
    public private(set) var position: Double
    public private(set) var night: Bool
    public private(set) var isDragging = false

    /// On the white piece: no tint (Berlin).
    public var isNeutral: Bool { ThemeLine.hue(at: position) == nil }

    var knobColor: UIColor { ThemeLine.color(at: position, night: night) }

    @ObservationIgnored public var onSettle: ((ThemeSelection) -> Void)?
    private let feedback = UISelectionFeedbackGenerator()
    private var lastAnchor: Anchor?

    public init(initialTheme: ThemeSelection, onSettle: ((ThemeSelection) -> Void)? = nil) {
        self.onSettle = onSettle
        theme = initialTheme
        settledTheme = initialTheme
        (position, night) = Self.place(of: initialTheme)
    }

    func drag(to position: Double) {
        isDragging = true
        move(to: position, settle: false)
    }

    func endDrag() {
        isDragging = false
        move(to: position, settle: true)
    }

    func setNight(_ night: Bool) {
        guard night != self.night else { return }
        self.night = night
        move(to: position, settle: true)
    }
}

private extension DSThemeLineModel {
    struct Anchor: Equatable {
        let theme: ThemeSelection
        let hue: Double
    }

    /// The designed hue themes, at their seeds' hues. They are light themes.
    static let anchors = [
        Anchor(theme: .tokyo, hue: 13.7),
        Anchor(theme: .lisbon, hue: 49.63),
        Anchor(theme: .malta, hue: 162.48)
    ]

    static let snapDegrees = 10.0

    static func place(of theme: ThemeSelection) -> (position: Double, night: Bool) {
        if theme == .berlinDay || theme == .berlinNight {
            return (0.5, theme.isNight)
        }
        if let anchor = anchors.first(where: { $0.theme == theme }) {
            return (ThemeLine.position(ofHue: anchor.hue), false)
        }
        if let degrees = theme.hueDegrees {
            return (ThemeLine.position(ofHue: Double(degrees)), theme.isNight)
        }
        return (ThemeLine.position(ofHue: anchors[0].hue), false)
    }

    func move(to newPosition: Double, settle: Bool) {
        var target = min(1, max(0, newPosition))
        let next: ThemeSelection
        var nearAnchor: Anchor?

        if let hue = ThemeLine.hue(at: target) {
            nearAnchor = night ? nil : Self.anchors.first { anchor in
                let distance = ThemeLine.wrapPositive(hue - anchor.hue + 180) - 180
                return abs(distance) < Self.snapDegrees
            }
            if settle, let anchor = nearAnchor {
                target = ThemeLine.position(ofHue: anchor.hue)
                next = anchor.theme
            } else {
                next = .hue(Int(hue.rounded()) % 360, night: night)
            }
        } else {
            if settle {
                target = 0.5
            }
            next = night ? .berlinNight : .berlinDay
        }

        if nearAnchor != nil, nearAnchor != lastAnchor {
            feedback.selectionChanged()
        }
        lastAnchor = nearAnchor
        position = target
        // set only on a change: everything drawn in the theme follows it, and a drag moves the knob every frame
        if next != theme {
            theme = next
        }

        if settle, next != settledTheme {
            settledTheme = next
            onSettle?(next)
        }
    }
}
