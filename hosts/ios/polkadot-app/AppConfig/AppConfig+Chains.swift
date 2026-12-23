import ChainRegistry

extension AppConfig {
    /// The chain ids from the `chainIds` of the build config this build bundles.
    enum Chains {
        static let chatChain: ChainModel.Id = peopleChain
        static let relayChain: ChainModel.Id = TrUAPIBundledStack.chainId(role: .relay)
        static let peopleChain: ChainModel.Id = TrUAPIBundledStack.chainId(role: .people)
        static let bulletInChain: ChainModel.Id = TrUAPIBundledStack.chainId(role: .bulletin)
        static let assethubChain: ChainModel.Id = TrUAPIBundledStack.chainId(role: .assetHub)
    }
}
