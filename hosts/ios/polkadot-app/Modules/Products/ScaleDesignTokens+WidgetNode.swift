import PolkadotUI
import Products
import SwiftUI

// MARK: - Enum Mapping

extension ScaleArrangement {
    var toNodeArrangement: CustomMessageWidgetNode.Arrangement {
        switch self {
        case .start: .start
        case .end: .end
        case .center: .center
        case .spaceBetween: .spaceBetween
        case .spaceAround: .spaceAround
        case .spaceEvenly: .spaceEvenly
        }
    }
}

extension ScaleButtonVariant {
    var toNodeVariant: CustomMessageWidgetNode.ButtonVariant {
        switch self {
        case .primary: .primary
        case .secondary: .secondary
        case .text: .text
        }
    }
}

// MARK: - Alignment Conversions

extension ScaleContentAlignment {
    var swiftUIAlignment: Alignment {
        switch self {
        case .topStart: .topLeading
        case .topCenter: .top
        case .topEnd: .topTrailing
        case .centerStart: .leading
        case .center: .center
        case .centerEnd: .trailing
        case .bottomStart: .bottomLeading
        case .bottomCenter: .bottom
        case .bottomEnd: .bottomTrailing
        }
    }
}

extension ScaleHorizontalAlignment {
    var swiftUIAlignment: HorizontalAlignment {
        switch self {
        case .start: .leading
        case .center: .center
        case .end: .trailing
        }
    }
}

extension ScaleVerticalAlignment {
    var swiftUIAlignment: VerticalAlignment {
        switch self {
        case .top: .top
        case .center: .center
        case .bottom: .bottom
        }
    }
}

// MARK: - Typography Mapping

extension ScaleTypographyStyle {
    var toLabelStyle: PolkadotUI.LabelStyle {
        switch self {
        case .titleXL: .title32SemiBold()
        case .headline: .headline16Medium()
        case .bodyM: .body16Regular()
        case .bodyS: .body14Regular()
        case .caption: .caption12Regular()
        }
    }
}
