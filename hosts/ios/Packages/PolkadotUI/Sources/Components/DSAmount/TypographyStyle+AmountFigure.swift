import DesignSystem

public extension TypographyStyle {
    /// A large amount's style by how many digits it has, smaller as it grows.
    static func amountFigure(digits count: Int) -> TypographyStyle {
        switch count {
        case 0 ... 3: .displayLarge
        case 4 ... 5: .displayMedium
        default: .displaySmall
        }
    }
}
