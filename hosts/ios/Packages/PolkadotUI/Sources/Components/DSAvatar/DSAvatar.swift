import DesignSystem
import SwiftUI

public struct DSAvatar: View, Equatable {
    private let viewModel: AvatarViewModel
    private let size: DSLetterAvatar.Size
    private let contentMode: ContentMode

    /// `contentMode` sets how an image fills the circle: `.fit` keeps a mark
    /// whose artwork reaches its edges whole.
    public init(viewModel: AvatarViewModel, size: DSLetterAvatar.Size, contentMode: ContentMode = .fill) {
        self.viewModel = viewModel
        self.size = size
        self.contentMode = contentMode
    }

    public var body: some View {
        if let image = viewModel.image {
            Image(uiImage: image)
                .resizable()
                .aspectRatio(contentMode: contentMode)
                .frame(width: size.dimension, height: size.dimension)
                .clipShape(Circle())
        } else {
            DSLetterAvatar(
                letter: viewModel.text ?? "",
                background: viewModel.backgroundColor.map { Color($0) } ?? .avatarBgAmethyst,
                foreground: viewModel.textColor.map { Color($0) } ?? .avatarFgAmethyst,
                size: size
            )
        }
    }
}

public extension DSAvatar {
    static func placeholder(of size: DSLetterAvatar.Size) -> DSAvatar {
        DSAvatar(viewModel: .colored(text: "", colorSeed: ""), size: size)
    }
}
