import UIKit
import SwiftUI

public struct AvatarViewModel: Hashable {
    public let backgroundColor: UIColor?
    public let image: UIImage?
    public let textColor: UIColor?
    public let text: String?

    public static func colored(text: String, colorSeed: String) -> AvatarViewModel {
        let palette = AvatarColorPalette.color(for: colorSeed)
        return AvatarViewModel(
            backgroundColor: UIColor(palette.background),
            image: nil,
            textColor: UIColor(palette.text),
            text: text.uppercased()
        )
    }

    /// `icon`, or while there is none `monogram` on a set colour, for marks
    /// that are not tied to a person.
    public static func iconOrMonogram(
        _ icon: UIImage?,
        monogram: String,
        background: UIColor,
        textColor: UIColor
    ) -> AvatarViewModel {
        guard let icon else {
            return AvatarViewModel(backgroundColor: background, image: nil, textColor: textColor, text: monogram)
        }
        return image(icon)
    }

    public static func image(_ image: UIImage) -> AvatarViewModel {
        AvatarViewModel(
            backgroundColor: nil,
            image: image,
            textColor: nil,
            text: nil
        )
    }

    private init(
        backgroundColor: UIColor?,
        image: UIImage?,
        textColor: UIColor?,
        text: String?
    ) {
        self.backgroundColor = backgroundColor
        self.image = image
        self.textColor = textColor
        self.text = text
    }
}
