import ChainRegistry

extension AppConfig {
    enum Chains {
        static let chatChain: ChainModel.Id = peopleChain
        static let relayChain: ChainModel.Id = KnownChainId.relay
        static let peopleChain: ChainModel.Id = KnownChainId.people
        static let bulletInChain: ChainModel.Id = KnownChainId.bulletin
        static let assethubChain: ChainModel.Id = KnownChainId.assetHub
    }
}
