import ChainRegistry
import Foundation
import TrUAPIHost

@testable import polkadot_app

final class MockStackChainsSource: StackChainsSourceProtocol {
    /// If not set, the source gives a chain for each entry of the list it is asked with.
    var chainsToReturn: [StackChain]?
    var errorToThrow: Error?
    /// Runs while the sync reads the chains.
    var onRead: () -> Void = {}

    func chains(chainList: String) throws -> [StackChain] {
        onRead()
        if let errorToThrow {
            throw errorToThrow
        }
        return try chainsToReturn
            ?? JSONDecoder().decode([RemoteChainModel].self, from: Data(chainList.utf8)).map { .stub($0) }
    }
}

extension StackChain {
    static func stub(_ model: RemoteChainModel, hasEntry: Bool = true) -> StackChain {
        let hostChain = HostChain(
            role: model.name,
            chainId: model.chainId,
            genesisHash: Data(count: 32),
            rpc: [],
            cacheKey: "a"
        )
        return StackChain(hostChain: hostChain, model: model, hasEntry: hasEntry)
    }
}
