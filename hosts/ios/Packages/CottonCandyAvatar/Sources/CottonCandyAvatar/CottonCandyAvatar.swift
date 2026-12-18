import SwiftUI

/// The avatar's disc: base gradient, two clouds side by side, and the edge glow. Fills the smaller side of its frame.
public struct CottonCandyBackground: View, Equatable {
    private let spec: CottonCandySpec

    public init(spec: CottonCandySpec) {
        self.spec = spec
    }

    public var body: some View {
        Canvas { context, size in
            let side = min(size.width, size.height), k = side / 1_024
            context.translateBy(x: (size.width - side) / 2, y: (size.height - side) / 2)
            context.scaleBy(x: k, y: k)
            let disc = Path(ellipseIn: CGRect(x: 0, y: 0, width: 1_024, height: 1_024))
            context.clip(to: disc)

            let axis = spec.axis.map { CGFloat($0) }
            let base = Gradient(stops: [
                .init(color: spec.pale1.color, location: CottonCandyRecipe.base.0),
                .init(color: spec.pale2.color, location: CottonCandyRecipe.base.1),
            ])
            context.fill(
                Path(CGRect(x: 0, y: 0, width: 1_024, height: 1_024)),
                with: .linearGradient(
                    base,
                    startPoint: CGPoint(x: axis[0], y: axis[1]),
                    endPoint: CGPoint(x: axis[2], y: axis[3])
                )
            )

            for (cloud, colour) in zip(spec.clouds, [spec.one, spec.two]) {
                var layer = context
                layer.translateBy(x: CGFloat(cloud.x), y: CGFloat(cloud.y))
                layer.rotate(by: .degrees(Double(cloud.rotation)))
                layer.scaleBy(x: 1, y: CGFloat(cloud.ry) / CGFloat(cloud.rx))
                let reach = CGFloat(cloud.rx) * CottonCandyRecipe.cloudReach
                layer.fill(
                    Path(ellipseIn: CGRect(x: -reach, y: -reach, width: 2 * reach, height: 2 * reach)),
                    with: .radialGradient(
                        colour.gradient(CottonCandyRecipe.cloud),
                        center: .zero,
                        startRadius: 0,
                        endRadius: reach
                    )
                )
            }

            context.fill(
                disc,
                with: .radialGradient(
                    spec.edge.gradient(CottonCandyRecipe.edge),
                    center: CGPoint(x: 512, y: 512),
                    startRadius: 0,
                    endRadius: 512
                )
            )
        }
        .accessibilityHidden(true)
    }
}

public extension View {
    /// Colours a letter drawn over ``CottonCandyBackground`` and gives it the soft shadow the spec asks for.
    /// `size` is the avatar's diameter. The font stays the host's, in its light weight.
    func cottonCandyLetter(_ spec: CottonCandySpec, size: CGFloat) -> some View {
        fontWeight(.light)
            .foregroundStyle(spec.ink.color)
            .shadow(
                color: spec.inkShadow.color.opacity(CottonCandyRecipe.letterShadowOpacity),
                radius: CottonCandyRecipe.letterShadowSigma * size / 1_024
            )
    }
}

/// A complete avatar: the disc with a letter over it in the given font.
public struct CottonCandyAvatar: View, Equatable {
    private let spec: CottonCandySpec
    private let letter: String
    private let size: CGFloat
    private let font: Font

    public init(spec: CottonCandySpec, letter: String, size: CGFloat, font: Font) {
        self.spec = spec
        self.letter = letter
        self.size = size
        self.font = font
    }

    /// `colorSeed` as the app passes it today: an account ID in hex, or any other identifier.
    public init(colorSeed: String, letter: String, size: CGFloat, font: Font) {
        self.init(
            spec: CottonCandySpec(seed: CottonCandySpec.seed(colorSeed: colorSeed)),
            letter: letter,
            size: size,
            font: font
        )
    }

    public var body: some View {
        Text(letter)
            .font(font)
            .lineLimit(1)
            .cottonCandyLetter(spec, size: size)
            .frame(width: size, height: size)
            .background { CottonCandyBackground(spec: spec) }
    }
}

extension CottonCandySpec.RGB {
    var color: Color {
        Color(.sRGB, red: Double(red) / 255, green: Double(green) / 255, blue: Double(blue) / 255)
    }

    func gradient(_ stops: [(Double, Double)]) -> Gradient {
        Gradient(stops: stops.map { .init(color: color.opacity($0.1), location: $0.0) })
    }
}
