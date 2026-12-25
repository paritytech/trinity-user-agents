import ExternalAccessibility
import UIKit

/// What a screen puts in the Top bar.
public struct TopBarItem {
    /// The way out of the screen, at the start of the bar.
    public struct Back {
        public enum Style {
            case back
            case close
        }

        public let style: Style
        public let accessibilityLabel: String
        public let action: () -> Void

        public init(style: Style = .back, accessibilityLabel: String, action: @escaping () -> Void) {
            self.style = style
            self.accessibilityLabel = accessibilityLabel
            self.action = action
        }
    }

    /// The round picture before the title.
    public enum Image: Equatable {
        /// The logo the bar was made with.
        case logo
        /// `icon` loads over `placeholder`, which shows until it arrives.
        case avatar(placeholder: AvatarViewModel, icon: AnyImageViewModel?)
    }

    /// A round button between the title and the bar's accessory.
    public struct Button {
        public let image: UIImage
        public let accessibilityLabel: String
        public let accessibilityId: (any AccessibilityIdentifying)?
        /// What the dot on the button means, for VoiceOver. Nil shows no dot.
        public let dotAccessibilityValue: String?
        public let action: () -> Void

        public init(
            image: UIImage,
            accessibilityLabel: String,
            accessibilityId: (any AccessibilityIdentifying)? = nil,
            dotAccessibilityValue: String? = nil,
            action: @escaping () -> Void
        ) {
            self.image = image
            self.accessibilityLabel = accessibilityLabel
            self.accessibilityId = accessibilityId
            self.dotAccessibilityValue = dotAccessibilityValue
            self.action = action
        }
    }

    /// An empty title shows no name.
    public let title: String
    public let image: Image?
    public let menu: UIMenu?
    public let back: Back?
    /// In order from the title to the accessory.
    public let buttons: [Button]

    public init(
        title: String,
        image: Image? = nil,
        menu: UIMenu? = nil,
        back: Back? = nil,
        buttons: [Button] = []
    ) {
        self.title = title
        self.image = image
        self.menu = menu
        self.back = back
        self.buttons = buttons
    }
}
