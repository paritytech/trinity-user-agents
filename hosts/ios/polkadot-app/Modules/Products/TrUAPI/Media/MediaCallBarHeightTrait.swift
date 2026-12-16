import UIKit

/// The height of the in-call bar, set on the scene because the bar sits in its own window.
/// Screens that reach the top of the app window add it to their safe area.
struct MediaCallBarHeightTrait: UITraitDefinition {
    static let defaultValue: CGFloat = 0
}

extension UITraitCollection {
    var mediaCallBarHeight: CGFloat { self[MediaCallBarHeightTrait.self] }
}
