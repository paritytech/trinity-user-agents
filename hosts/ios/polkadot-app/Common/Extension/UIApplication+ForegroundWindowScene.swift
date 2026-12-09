import UIKit

extension UIApplication {
    /// The window scene active in the foreground, or else any connected one.
    var foregroundWindowScene: UIWindowScene? {
        let scenes = connectedScenes.compactMap { $0 as? UIWindowScene }
        return scenes.first { $0.activationState == .foregroundActive } ?? scenes.first
    }
}
