import DesignSystem
import PolkadotUI
import TrUAPIHost
import UIKit

/// What a funding provider is called and looks like, from the root manifest
/// of the provider's product.
struct FundingProviderBrand: Equatable {
    let name: String
    let icon: UIImage?

    /// The provider's icon, or its first letter.
    var avatar: AvatarViewModel {
        .iconOrMonogram(
            icon,
            monogram: String(name.prefix(1)).uppercased(),
            background: .bgSurfaceNested,
            textColor: .fgPrimary
        )
    }

    static func placeholder(for providerId: ProductId) -> FundingProviderBrand {
        let label = providerId.rawValue.split(separator: ".").first.map(String.init) ?? providerId.rawValue
        return FundingProviderBrand(name: label.capitalized, icon: nil)
    }
}

protocol FundingProviderBranding: Sendable {
    func brand(for providerId: ProductId) async -> FundingProviderBrand
}
