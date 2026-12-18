import Testing
import Foundation
@testable import ChainRegistry

struct ConnectionFactoryTests {
    // Every app starting at a chain's first node would put the chain's whole load on one provider,
    // and a reconnect after a dead node must reach the next one rather than the same.
    @Test func chainSocketsStartAtTheRoundRobinStartAndMoveOnByAttempt() throws {
        let urls = ["wss://a.example", "wss://b.example", "wss://c.example"]
        let factory = ConnectionFactory(
            apiKeysProvider: NoApiKeys(),
            logger: SilentLogger(),
            operationQueue: OperationQueue(),
            reachabilityManager: nil,
            roundRobinStart: 5
        )
        let chain = makeChain(urls: urls)

        let dialled = try (0 ..< 3).map { attempt in
            try factory.createChainSocket(for: chain, attempt: attempt).url.absoluteString
        }

        #expect(dialled == ["wss://c.example", "wss://a.example", "wss://b.example"])
    }
}

private struct NoApiKeys: ConnectionApiKeysProviding {
    func getKey(by _: String) -> String? { nil }
}

private extension ConnectionFactoryTests {
    func makeChain(urls: [String]) -> ChainModel {
        let nodes = urls.enumerated().map { index, url in
            ChainNodeModel(url: url, name: url, order: Int16(index), features: nil)
        }

        return ChainModel(
            chainId: "chain",
            parentId: nil,
            name: "Test",
            assets: [],
            nodes: Set(nodes),
            nodeSwitchStrategy: .roundRobin,
            addressPrefix: 0,
            explicitGenesisHash: nil,
            types: nil,
            icon: nil,
            options: nil,
            externalApis: nil,
            explorers: nil,
            order: 0,
            additional: nil,
            syncMode: .full
        )
    }
}
