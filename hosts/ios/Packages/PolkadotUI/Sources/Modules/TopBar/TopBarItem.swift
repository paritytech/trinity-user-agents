import UIKit

/// What a screen puts in the Top bar.
public struct TopBarItem {
    public let title: String
    public let showsLogo: Bool
    public let menu: UIMenu?
    /// Runs on a tap on the title when there is no menu.
    public let backAction: (() -> Void)?

    public init(title: String, showsLogo: Bool = false, menu: UIMenu? = nil, backAction: (() -> Void)? = nil) {
        self.title = title
        self.showsLogo = showsLogo
        self.menu = menu
        self.backAction = backAction
    }
}
