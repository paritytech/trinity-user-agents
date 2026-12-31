import Foundation

/// Everything a Cotton Candy avatar is drawn from, computed from a 32-bit seed.
///
/// A port of `avatarSpec` in `docs/design/cotton-candy-avatar/cotton-candy-avatar.mjs`, step for step: the order of
/// random draws and of every floating-point operation is the same, so all platforms give the same avatar. The tests
/// check this port against `vectors.txt`, the expected output for 1212 inputs.
public struct CottonCandySpec: Hashable, Sendable {
    public static let version = 1

    public enum Family: String, Hashable, Sendable { case bright, muted, sunny }
    /// How the disc is shared: equally, or with the main or the second colour taking more of it.
    public enum Split: String, Hashable, Sendable { case even, main, second }

    public struct RGB: Hashable, Sendable {
        public let red: UInt8, green: UInt8, blue: UInt8
        public var hex: String { String(format: "#%02x%02x%02x", red, green, blue) }
    }

    /// A cloud in a 1024 square: centre, radii, and the rotation of the ellipse in degrees.
    public struct Cloud: Hashable, Sendable {
        public let x: Int, y: Int, rx: Int, ry: Int, rotation: Int
    }

    public let seed: UInt32
    public let family: Family
    public let split: Split
    public let cloudTone: String
    public let groundTone: String
    public let lighter: Bool
    public let hues: [Int]
    public let one: RGB, two: RGB, pale1: RGB, pale2: RGB, edge: RGB, ink: RGB, inkShadow: RGB
    /// The base gradient runs from (axis[0], axis[1]) to (axis[2], axis[3]) in the 1024 square.
    public let axis: [Int]
    public let clouds: [Cloud]

    // MARK: - Seeds

    /// FNV-1a over bytes: the 32-byte account ID for people, the UTF-8 of any other identifier.
    public static func seed(bytes: some Sequence<UInt8>) -> UInt32 {
        var h: UInt32 = 2_166_136_261
        for b in bytes {
            h = (h ^ UInt32(b)) &* 16_777_619
        }
        return h
    }

    public static func seed(text: String) -> UInt32 { seed(bytes: Array(text.utf8)) }

    /// For the app's string colour seeds: 64 hex digits (with or without 0x) are an account ID and are read as its
    /// 32 bytes, the same bytes Android uses; anything else is UTF-8.
    public static func seed(colorSeed: String) -> UInt32 {
        let hex = colorSeed.hasPrefix("0x") ? String(colorSeed.dropFirst(2)) : colorSeed
        if hex.count == 64, let bytes = bytes(hex: hex) { return seed(bytes: bytes) }
        return seed(text: colorSeed)
    }

    private static func bytes(hex: String) -> [UInt8]? {
        var out: [UInt8] = []
        out.reserveCapacity(hex.count / 2)
        var index = hex.startIndex
        while index < hex.endIndex {
            let next = hex.index(index, offsetBy: 2)
            guard let byte = UInt8(hex[index ..< next], radix: 16) else { return nil }
            out.append(byte)
            index = next
        }
        return out
    }

    // MARK: - Algorithm

    /// mulberry32: numbers in [0, 1) from a 32-bit seed.
    struct Random {
        var state: UInt32
        mutating func next() -> Double {
            state = state &+ 0x6D2B_79F5
            var t = (state ^ (state >> 15)) &* (1 | state)
            t = (t &+ ((t ^ (t >> 7)) &* (61 | t))) ^ t
            return Double(t ^ (t >> 14)) / 4_294_967_296
        }
    }

    private struct FamilyTable {
        let cloud: [String: (Double, Double)]
        let ground: [String: (Double, Double)]
        let second: (Double, Double, Double)
    }

    private static let families: [Family: FamilyTable] = [
        .bright: FamilyTable(
            cloud: ["dark": (0.45, 0.18), "deep": (0.52, 0.2), "vivid": (0.61, 0.23)],
            ground: ["pale": (0.94, 0.035), "tinted": (0.87, 0.08), "rich": (0.8, 0.11)],
            second: (0.06, 0.67, 0.4)
        ),
        .muted: FamilyTable(
            cloud: ["dark": (0.42, 0.07), "deep": (0.48, 0.08), "vivid": (0.55, 0.09)],
            ground: ["pale": (0.93, 0.02), "tinted": (0.86, 0.04), "rich": (0.78, 0.055)],
            second: (0.06, 0.62, 0.36)
        ),
        .sunny: FamilyTable(
            cloud: ["dark": (0.78, 0.16), "deep": (0.83, 0.17), "vivid": (0.88, 0.18)],
            ground: ["pale": (0.97, 0.03), "tinted": (0.94, 0.06), "rich": (0.9, 0.09)],
            second: (0.05, 0.94, 0.74)
        ),
    ]

    static func round(_ v: Double) -> Int { Int((v + 0.5).rounded(.down)) }

    static func wrap(_ h: Double) -> Double {
        (h.truncatingRemainder(dividingBy: 360) + 360).truncatingRemainder(dividingBy: 360)
    }

    /// OKLCH to sRGB; chroma is lowered in steps of 0.005 until the colour fits.
    static func lchRgb(_ L: Double, _ C: Double, _ h: Double) -> RGB {
        let ang = h * Double.pi / 180, cosA = cos(ang), sinA = sin(ang)
        var c = C
        while c >= 0 {
            let a = c * cosA, b = c * sinA
            let l_ = L + 0.3963377774 * a + 0.2158037573 * b
            let m_ = L - 0.1055613458 * a - 0.0638541728 * b
            let s_ = L - 0.0894841775 * a - 1.291485548 * b
            let l = l_ * l_ * l_, m = m_ * m_ * m_, s = s_ * s_ * s_
            let rgb = [
                4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
                -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
                -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s,
            ]
            if rgb.allSatisfy({ $0 >= -0.0005 && $0 <= 1.0005 }) {
                let v = rgb.map { x -> UInt8 in
                    let x = min(1, max(0, x))
                    return UInt8(round((x <= 0.0031308 ? 12.92 * x : 1.055 * pow(x, 1 / 2.4) - 0.055) * 255))
                }
                return RGB(red: v[0], green: v[1], blue: v[2])
            }
            c -= 0.005
        }
        return RGB(red: 128, green: 128, blue: 128)
    }

    public init(seed: UInt32) {
        self.seed = seed
        var r = Random(state: seed)
        let sunnyHue = { (h: Double) -> Bool in let w = Self.wrap(h); return w > 55 && w < 135 }
        let h1 = r.next() * 360
        // the second colour: 22-36° one way or the other
        let dv = r.next()
        let drift = (dv < 0.5 ? -1.0 : 1.0) * (22 + (dv < 0.5 ? dv : dv - 0.5) * 2 * 14)
        lighter = r.next() < 0.5
        var k = r.next()
        var split = Split.second
        for (name, w) in [(Split.even, 0.4), (.main, 0.3), (.second, 0.3)] {
            if k < w { split = name; break }
            k -= w
        }
        self.split = split
        let cv = r.next()
        cloudTone = cv < 0.25 ? "dark" : cv < 0.55 ? "deep" : "vivid"
        let bv = r.next()
        groundTone = bv < 0.3 ? "tinted" : bv < 0.48 ? "rich" : "pale"
        let family: Family
        if sunnyHue(h1) { _ = r.next(); family = .sunny } else { family = r.next() < 0.2 ? .muted : .bright }
        self.family = family
        let table = Self.families[family]!
        let second = family != .sunny && sunnyHue(h1 + drift) ? -drift : drift
        let h2 = Self.wrap(h1 + second)
        func col(_ L0: Double, _ C: Double, _ h: Double) -> RGB {
            var L = L0
            if family == .bright, h > 20, h < 55 { L += (h - 20) / 35 * max(0, 0.65 - L) * 0.9 }
            if family != .sunny, h > 130, h < 210 { L -= 0.05 * sin((h - 130) / 80 * Double.pi) }
            if family == .sunny, abs(h - 100) < 30 { L = min(0.95, L + 0.1 * cos((h - 100) * Double.pi / 60)) }
            return Self.lchRgb(L, C, h)
        }
        let (hotL, hotC) = table.cloud[cloudTone]!, (paleL, paleC) = table.ground[groundTone]!
        let (step, ceil, floor) = table.second
        let L2 = lighter ? min(hotL + step, ceil) : max(hotL - step, floor)
        hues = [Self.round(h1), Self.round(h2)]
        one = col(hotL, hotC, h1)
        two = col(L2, hotC, h2)
        pale1 = Self.lchRgb(paleL, paleC, h1)
        pale2 = Self.lchRgb(paleL, paleC, h2)
        edge = Self.lchRgb(0.98, 0.035, Self.wrap(h1 + second / 2))
        let white = RGB(red: 255, green: 255, blue: 255)
        ink = family == .sunny ? Self.lchRgb(0.31, 0.07, h1) : white
        inkShadow = family == .sunny ? Self.lchRgb(paleL, paleC, h1) : white

        // where the clouds sit: side by side along an axis that turns with the seed
        var q = Random(state: seed ^ 0x5BD1_E995)
        let a = q.next() * 2 * Double.pi, ux = cos(a), uy = sin(a)
        let r1: Double, r2: Double
        switch split {
        case .even: r1 = 330 + q.next() * 40; r2 = 330 + q.next() * 40
        case .main: r1 = 390 + q.next() * 40; r2 = 280 + q.next() * 30
        case .second: r1 = 280 + q.next() * 30; r2 = 390 + q.next() * 40
        }
        let seam = (r1 - r2) * 0.35, c1 = seam - r1 + 110, c2 = seam + r2 - 110
        let s1 = (q.next() - 0.5) * 120, s2 = (q.next() - 0.5) * 120
        let rot = Self.round(a * 180 / Double.pi)
        let x1 = 512 + ux * c1 - uy * s1, y1 = 512 + uy * c1 + ux * s1
        let x2 = 512 + ux * c2 - uy * s2, y2 = 512 + uy * c2 + ux * s2
        let ry1 = Self.round(r1 * (1 + q.next() * 0.3))
        let ry2 = Self.round(r2 * (1 + q.next() * 0.3))
        axis = [
            Self.round(512 - ux * 512),
            Self.round(512 - uy * 512),
            Self.round(512 + ux * 512),
            Self.round(512 + uy * 512)
        ]
        clouds = [
            Cloud(x: Self.round(x1), y: Self.round(y1), rx: Self.round(r1), ry: ry1, rotation: rot),
            Cloud(x: Self.round(x2), y: Self.round(y2), rx: Self.round(r2), ry: ry2, rotation: rot),
        ]
    }
}

/// How a spec is drawn, the same on every platform. Everything is in a 1024 square, clipped to the circle.
public enum CottonCandyRecipe {
    /// A linear gradient along the axis: pale1 at the first offset, pale2 at the second.
    public static let base: (Double, Double) = (0.25, 0.75)
    /// Each cloud is an elliptical radial gradient of its colour reaching this many times its radii.
    public static let cloudReach = 5.0 / 3.0
    /// (offset, alpha) stops of a cloud: falls off like a Gaussian blur, half at the radius itself.
    public static let cloud: [(Double, Double)] = [
        (0, 1),
        (0.3, 0.966),
        (0.45, 0.81),
        (0.6, 0.49),
        (0.7, 0.25),
        (0.8, 0.1),
        (0.9, 0.03),
        (1, 0)
    ]
    /// (offset, alpha) stops of the edge glow, a radial gradient of the edge colour over the whole disc.
    public static let edge: [(Double, Double)] = [(0.5, 0), (0.74, 0.16), (0.9, 0.42), (1, 0.72)]
    /// The letter's shadow: a copy in inkShadow at this opacity, Gaussian-blurred with this standard deviation.
    public static let letterShadowOpacity = 0.55
    public static let letterShadowSigma = 16.0
}
