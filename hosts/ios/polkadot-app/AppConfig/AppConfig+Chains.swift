import ChainRegistry

extension AppConfig {
    /// The ids of the chains the app uses. A chain's id is its role in the Trinity stack, the same in every environment.
    enum Chains {
        static let chatChain: ChainModel.Id = peopleChain
        static let relayChain: ChainModel.Id = "Relay"
        static let peopleChain: ChainModel.Id = "People"
        static let bulletInChain: ChainModel.Id = "Bulletin"
        static let assethubChain: ChainModel.Id = "AssetHub"
        /// The chains the app's own features read. The launch waits for them, and the app keeps their runtime metadata.
        /// To any other chain of the stack it keeps only a connection.
        static let ownChains: Set<ChainModel.Id> = [peopleChain, bulletInChain, assethubChain]
    }
}
