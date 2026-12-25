import Foundation
import SubstrateSdk

enum SupportedAssets {
    static let pas = ChainAssetId(chainId: AppConfig.Chains.assethubChain, assetId: 0)
    /// The same id in every environment. The "Bundle Trinity stacks" build phase refuses a build config whose
    /// `paymentAssetIds` gives another one for People.
    static let paymentAsset = ChainAssetId(chainId: AppConfig.Chains.peopleChain, assetId: 1)

    #if UNSTABLE
        static let dotUnstablePPL = ChainAssetId(chainId: AppConfig.Chains.peopleChain, assetId: 0)
    #else
        static let pasPPL = ChainAssetId(chainId: AppConfig.Chains.peopleChain, assetId: 0)
    #endif
}
