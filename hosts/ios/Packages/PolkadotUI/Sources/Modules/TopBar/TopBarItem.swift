import UIKit

/// What a screen puts in the Top bar.
public struct TopBarItem {
    /// The way back from the screen, which shows the Back button.
    public struct Back {
        public let accessibilityLabel: String
        public let action: () -> Void

        public init(accessibilityLabel: String, action: @escaping () -> Void) {
            self.accessibilityLabel = accessibilityLabel
            self.action = action
        }
    }

    public let title: String
    public let showsLogo: Bool
    public let menu: UIMenu?
    public let back: Back?

    public init(title: String, showsLogo: Bool = false, menu: UIMenu? = nil, back: Back? = nil) {
        self.title = title
        self.showsLogo = showsLogo
        self.menu = menu
        self.back = back
    }
}
