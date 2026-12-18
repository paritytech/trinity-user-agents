import Foundation
import SubstrateSdk
import ChainRegistry

enum AppConfig {
    static var termsOfUseLink: URL { Brand.termsURL }

    static var privacyPolicyLink: URL { Brand.privacyURL }

    static var contactEmail: String { Brand.contactEmail }

    static let timestampRefreshInterval: TimeInterval = 60

    enum Assets {
        #if UNSTABLE
            static let mainAsset: ChainAssetId = SupportedAssets.dDollar
        #else
            static let mainAsset: ChainAssetId = SupportedAssets.pusdPPL
        #endif

        static let pgasAsset: ChainAssetId = SupportedAssets.pgasAH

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
