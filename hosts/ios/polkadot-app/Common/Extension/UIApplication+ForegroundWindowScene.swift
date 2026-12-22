import UIKit

extension UIApplication {
    /// The window scene that is active in the foreground, or any connected window scene if none is.
    var foregroundWindowScene: UIWindowScene? {
        let scenes = connectedScenes.compactMap { $0 as? UIWindowScene }
        return scenes.first { $0.activationState == .foregroundActive } ?? scenes.first
    }
}
