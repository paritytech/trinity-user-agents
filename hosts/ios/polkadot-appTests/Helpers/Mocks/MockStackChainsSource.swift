import ChainRegistry
import TrUAPIHost

@testable import polkadot_app

final class MockStackChainsSource: StackChainsSourceProtocol {
    var chainsToReturn: [StackChain]
    var errorToThrow: Error?
    /// Runs while the sync reads the chains.
    var onRead: () -> Void = {}

    init(chains: [StackChain] = []) {
        chainsToReturn = chains
    }

    func chains() throws -> [StackChain] {
        onRead()
        if let errorToThrow {
            throw errorToThrow
        }
        return chainsToReturn
    }
}
