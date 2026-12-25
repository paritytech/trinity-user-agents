import Foundation
import Testing
import ChainRegistry

struct ConnectionFactoryTests {
    /// The core moves to the next node by asking for the next attempt. If each attempt drew a new order, it could be
    /// given the node that just failed again.
    @Test func attemptsOnAUniformChainVisitEveryNodeBeforeRepeating() throws {
        let factory = ConnectionFactory(
            apiKeysProvider: NoApiKeysProvider(),
            logger: SilentLogger(),
            operationQueue: OperationQueue(),
            reachabilityManager: nil
        )
        let nodeUrls = (0 ..< 8).map { "wss://node-\($0).example" }
        let chain = makeUniformChain(nodeUrls: nodeUrls)

        let visited = try (0 ... nodeUrls.count).map { attempt in
            try #require(factory.createChainSocket(for: chain, attempt: attempt) as? ChainSocket).url.absoluteString
        }

        #expect(Set(visited.dropLast()) == Set(nodeUrls))
        #expect(visited.last == visited.first)
    }
}

private struct NoApiKeysProvider: ConnectionApiKeysProviding {
    func getKey(by _: String) -> String? { nil }
}

private func makeUniformChain(nodeUrls: [String]) -> ChainModel {
    ChainModel(
        chainId: "chain",
        parentId: nil,
        name: "Test",
        assets: [],
        nodes: Set(nodeUrls.enumerated().map { index, url in
            ChainNodeModel(url: url, name: url, order: Int16(index), features: nil)
        }),
        nodeSwitchStrategy: .uniform,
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
