import ChainRegistry
import TrUAPIHost

@testable import polkadot_app

final class MockStackChainsSource: StackChainsSourceProtocol {
    var chainsToReturn: [StackChain]
    var errorToThrow: Error?
    /// The installed chains the last read was given.
    private(set) var installedChains: [ChainModel] = []
    /// Runs while the sync reads the chains.
    var onRead: () -> Void = {}

    init(chains: [StackChain] = []) {
        chainsToReturn = chains
    }

    func chains(installed: [ChainModel]) throws -> [StackChain] {
        installedChains = installed
        onRead()
        if let errorToThrow {
            throw errorToThrow
        }
        return chainsToReturn
    }
}
