import SwiftUI
import DesignSystem

extension NetworkCondition {
    /// Fine has no colour of its own: each place draws it in the neutral that suits its surroundings.
    func color(fine: Color) -> Color {
        switch self {
        case .fine:
            fine
        case .slow:
            .bgStatusWarning
        case .connecting:
            .fgTertiary
        case .offline:
            .bgStatusError
        }
    }
}
