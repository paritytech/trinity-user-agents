import SwiftUI
import UIKit

/// The line the theme is picked on, in three pieces: the colours from 40° to 200° on the left, white on its own in the
/// middle (black by night: no tint, Berlin), the colours from 200° round to Tokyo's red (13.7°) on the right. The reds
/// between 14° and 40° have no designed theme and are left out, so the two ends are not one colour.
enum ThemeLine {
    static let startHue = 40.0
    static let openHue = 200.0
    static let endHue = 360 + 13.7
    /// Half the white piece, as a share of the line.
    static let middle = 0.045
    /// Where the white piece starts and ends.
    static let colourShare = 0.5 - middle

    /// The hue at a position from 0 to 1, or nil on the white piece.
    static func hue(at position: Double) -> Double? {
        if position < 0.5 - middle {
            return startHue + min(1, position / colourShare) * (openHue - startHue)
        }
        if position > 0.5 + middle {
            let progress = min(1, (position - 1 + colourShare) / colourShare)
            return (openHue + progress * (endHue - openHue)).truncatingRemainder(dividingBy: 360)
        }
        return nil
    }

    static func position(ofHue hue: Double) -> Double {
        let hue = wrapPositive(hue)
        if hue >= startHue, hue < openHue {
            return (hue - startHue) / (openHue - startHue) * colourShare
        }
        let pastOpen = wrapPositive(hue - openHue)
        if pastOpen <= endHue - openHue {
            return 1 - colourShare + pastOpen / (endHue - openHue) * colourShare
        }
        let pastEnd = pastOpen - (endHue - openHue)
        let beforeStart = (startHue + 360 - openHue) - pastOpen
        return pastEnd < beforeStart ? 1 : 0
    }

    /// The colour the line shows at a position.
    static func color(at position: Double, night: Bool) -> UIColor {
        guard let hue = hue(at: position) else {
            return night ? .black : .white
        }
        return tone(hue, night: night)
    }

    /// The line's own colours: one lightness and chroma for every hue, so the run is even and none goes muddy;
    /// a touch lighter by night, so they glow on the dark paper.
    static func tone(_ hue: Double, night: Bool) -> UIColor {
        night
            ? OKLCH.color(lightness: 0.76, chroma: 0.15, hue: hue)
            : OKLCH.color(lightness: 0.74, chroma: 0.16, hue: hue)
    }

    static func leftGradient(night: Bool) -> Gradient { night ? Gradients.nightLeft : Gradients.dayLeft }
    static func rightGradient(night: Bool) -> Gradient { night ? Gradients.nightRight : Gradients.dayRight }

    static func wrapPositive(_ degrees: Double) -> Double {
        let remainder = degrees.truncatingRemainder(dividingBy: 360)
        return remainder < 0 ? remainder + 360 : remainder
    }
}

private extension ThemeLine {
    enum Gradients {
        static let dayLeft = gradient(from: startHue, to: openHue, night: false)
        static let dayRight = gradient(from: openHue, to: endHue, night: false)
        static let nightLeft = gradient(from: startHue, to: openHue, night: true)
        static let nightRight = gradient(from: openHue, to: endHue, night: true)
    }

    static func gradient(from start: Double, to end: Double, night: Bool) -> Gradient {
        let stopCount = 32
        return Gradient(colors: (0 ... stopCount).map { index in
            let hue = start + (end - start) * Double(index) / Double(stopCount)
            return Color(uiColor: tone(hue.truncatingRemainder(dividingBy: 360), night: night))
        })
    }
}

/// OKLCH to sRGB. A colour outside sRGB keeps its lightness and hue and gives up chroma until it fits.
private enum OKLCH {
    static func color(lightness: Double, chroma: Double, hue: Double) -> UIColor {
        var rgb = linear(lightness: lightness, chroma: chroma, hue: hue)
        if !inGamut(rgb) {
            var low = 0.0
            var high = chroma
            for _ in 0 ..< 14 {
                let mid = (low + high) / 2
                if inGamut(linear(lightness: lightness, chroma: mid, hue: hue)) {
                    low = mid
                } else {
                    high = mid
                }
            }
            rgb = linear(lightness: lightness, chroma: low, hue: hue)
        }
        let channels = rgb.map { value in (min(1, max(0, gamma(max(0, value)))) * 255).rounded() / 255 }
        return UIColor(red: channels[0], green: channels[1], blue: channels[2], alpha: 1)
    }

    static func linear(lightness: Double, chroma: Double, hue: Double) -> [Double] {
        let radians = hue * .pi / 180
        let a = chroma * cos(radians)
        let b = chroma * sin(radians)
        let long = pow(lightness + 0.3963377774 * a + 0.2158037573 * b, 3)
        let medium = pow(lightness - 0.1055613458 * a - 0.0638541728 * b, 3)
        let short = pow(lightness - 0.0894841775 * a - 1.2914855480 * b, 3)
        return [
            4.0767416621 * long - 3.3077115913 * medium + 0.2309699292 * short,
            -1.2684380046 * long + 2.6097574011 * medium - 0.3413193965 * short,
            -0.0041960863 * long - 0.7034186147 * medium + 1.7076147010 * short
        ]
    }

    static func inGamut(_ rgb: [Double]) -> Bool {
        rgb.allSatisfy { $0 >= -1e-4 && $0 <= 1 + 1e-4 }
    }

    static func gamma(_ value: Double) -> Double {
        value <= 0.0031308 ? 12.92 * value : 1.055 * pow(value, 1 / 2.4) - 0.055
    }
}
