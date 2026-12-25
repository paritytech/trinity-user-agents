import Foundation
import SubstrateSdk

enum SupportedAssets {
    static let pas = ChainAssetId(chainId: KnownChainId.assetHub, assetId: 0)
    /// The same id in every environment. The "Bundle Trinity stacks" build phase refuses a build config whose
    /// `paymentAssetIds` gives another one for People.
    static let paymentAsset = ChainAssetId(chainId: KnownChainId.people, assetId: 1)

    #if UNSTABLE
        static let dotUnstablePPL = ChainAssetId(chainId: KnownChainId.people, assetId: 0)
    #else
        static let pasPPL = ChainAssetId(chainId: KnownChainId.people, assetId: 0)
    #endif
}
