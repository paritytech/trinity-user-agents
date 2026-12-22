import Foundation
import SubstrateSdk

enum SupportedAssets {
    static let pas = ChainAssetId(chainId: KnownChainId.assetHub, assetId: 0)

    #if UNSTABLE
        static let dDollar = ChainAssetId(chainId: KnownChainId.people, assetId: 65)
        static let dotUnstablePPL = ChainAssetId(chainId: KnownChainId.people, assetId: 0)
    #else
        static let pusdPPL = ChainAssetId(chainId: KnownChainId.people, assetId: 1)
        static let pasPPL = ChainAssetId(chainId: KnownChainId.people, assetId: 0)
    #endif
}
