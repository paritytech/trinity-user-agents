import Foundation
import SubstrateSdk

enum AppConfig {
    static var termsOfUseLink: URL { Brand.termsURL }

    static var privacyPolicyLink: URL { Brand.privacyURL }

    static var contactEmail: String { Brand.contactEmail }

    static let timestampRefreshInterval: TimeInterval = 60

    enum Assets {
        static let mainAsset: ChainAssetId = SupportedAssets.paymentAsset

        static var all: [ChainAssetId] {
            [mainAsset]
        }

        #if UNSTABLE
            static let dimAsset = SupportedAssets.dotUnstablePPL
        #else
            static let dimAsset = SupportedAssets.pasPPL
        #endif
    }
}
