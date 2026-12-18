import Foundation
import SubstrateSdk
import Foundation_iOS
import SDKLogger
import SubstrateSdkExt

public protocol ConnectionFactoryProtocol {
    func createConnection(
        for chain: ChainNodeConnectable,
        delegate: WebSocketEngineDelegate?
    ) throws -> ChainConnection

    func createConnection(
        for node: ChainNodeModel,
        chain: ChainNodeConnectable,
        delegate: WebSocketEngineDelegate?
    ) throws -> ChainConnection

    func updateConnection(
        _ connection: ChainConnection,
        chain: ChainNodeConnectable
    )

    func updateOneShotConnection(
        _ connection: OneShotConnection,
        chain: ChainNodeConnectable
    )

    func createOneShotConnection(for chain: ChainNodeConnectable) throws -> OneShotConnection

    func createChainSocket(for chain: ChainNodeConnectable, attempt: Int) throws -> ChainSocketProtocol
}

public final class ConnectionFactory {
    public let apiKeysProvider: ConnectionApiKeysProviding
    public let logger: SDKLoggerProtocol
    public let operationQueue: OperationQueue
    public let reachabilityManager: ReachabilityManagerProtocol?
    /// Where a round robin list starts. Every app starting at the first node would put a chain's whole load on one
    /// provider, and the list stays the same between calls so that `createChainSocket` moves on by `attempt`.
    let roundRobinStart: Int

    public init(
        apiKeysProvider: ConnectionApiKeysProviding,
        logger: SDKLoggerProtocol,
        operationQueue: OperationQueue,
        reachabilityManager: ReachabilityManagerProtocol?,
        roundRobinStart: Int = .random(in: 0 ..< .max)
    ) {
        self.apiKeysProvider = apiKeysProvider
        self.logger = logger
        self.operationQueue = operationQueue
        self.reachabilityManager = reachabilityManager
        self.roundRobinStart = roundRobinStart
    }
}

public enum ConnectionFactoryError: Error {
    case noNodes
    case noApiKeys
    case invalidNode
}

extension ConnectionFactory: ConnectionFactoryProtocol {
    public func createConnection(
        for chain: ChainNodeConnectable,
        delegate: WebSocketEngineDelegate?
    ) throws -> ChainConnection {
        let urlModels = extractNodeUrls(
            from: chain,
            schemaPredicate: .wsProtocol
        )

        return try createConnection(
            urlModels: urlModels,
            for: chain,
            delegate: delegate
        )
    }

    public func createConnection(
        for node: ChainNodeModel,
        chain: ChainNodeConnectable,
        delegate: WebSocketEngineDelegate?
    ) throws -> ChainConnection {
        guard let urlModel = nodeUrl(from: node) else {
            throw ConnectionFactoryError.invalidNode
        }

        return try createConnection(
            urlModels: [urlModel],
            for: chain,
            delegate: delegate
        )
    }

    public func updateConnection(_ connection: ChainConnection, chain: ChainNodeConnectable) {
        let newUrlModels = extractNodeUrls(
            from: chain,
            schemaPredicate: .wsProtocol
        )
        let newUrls = newUrlModels.map(\.url)

        if Set(connection.urls) != Set(newUrls) {
            connection.changeUrls(newUrls)
        }
    }

    public func createOneShotConnection(for chain: ChainNodeConnectable) throws -> OneShotConnection {
        let urls = extractNodeUrls(
            from: chain,
            schemaPredicate: .urlPredicate
        ).map(\.url)

        let nodeSwitcher = JSONRRPCodeNodeSwitcher(codes: ConnectionNodeSwitchCode.allCodes)

        guard
            let connection = HTTPEngine(
                urls: urls,
                operationQueue: operationQueue,
                customNodeSwitcher: nodeSwitcher,
                timeout: TimeInterval(JSONRPCTimeout.withNodeSwitch),
                name: chain.name,
                logger: logger
            ) else {
            throw ConnectionFactoryError.noNodes
        }

        return connection
    }

    public func updateOneShotConnection(
        _ connection: OneShotConnection,
        chain: ChainNodeConnectable
    ) {
        let newUrls = extractNodeUrls(
            from: chain,
            schemaPredicate: .urlPredicate
        ).map(\.url)

        if Set(connection.urls) != Set(newUrls) {
            connection.changeUrls(newUrls)
        }
    }

    public func createChainSocket(for chain: ChainNodeConnectable, attempt: Int) throws -> ChainSocketProtocol {
        let urls = extractNodeUrls(
            from: chain,
            schemaPredicate: .wsProtocol
        ).map(\.url)

        guard !urls.isEmpty else {
            throw ConnectionFactoryError.noNodes
        }

        return ChainSocket(
            url: urls[attempt % urls.count],
            transportFactory: ConnectionTransportFactory(),
            logger: logger
        )
    }

    private func createConnection(
        urlModels: [ConnectionCreationParams],
        for chain: ChainNodeConnectable,
        delegate: WebSocketEngineDelegate?
    ) throws -> ChainConnection {
        let healthCheckMethod: HealthCheckMethod = chain.hasSubstrateRuntime ? .substrate : .websocketPingPong
        let nodeSwitcher = JSONRRPCodeNodeSwitcher(codes: ConnectionNodeSwitchCode.allCodes)

        let urls = urlModels.map(\.url)

        guard
            let connection = WebSocketEngine(
                urls: urls,
                connectionFactory: ConnectionTransportFactory(),
                customNodeSwitcher: nodeSwitcher,
                reachabilityManager: reachabilityManager,
                healthCheckMethod: healthCheckMethod,
                name: chain.name,
                logger: logger
            ) else {
            throw ConnectionFactoryError.noNodes
        }

        connection.delegate = delegate
        return connection
    }

    private func nodeUrl(from node: ChainNodeModel) -> ConnectionCreationParams? {
        let builder = URLBuilder(urlTemplate: node.url)

        guard let url = try? builder.buildBy(closure: { apiKeyType in
            guard let apiKey = apiKeysProvider.getKey(by: apiKeyType) else {
                throw ConnectionFactoryError.noApiKeys
            }

            return apiKey
        }) else {
            return nil
        }

        return ConnectionCreationParams(url: url)
    }

    private func extractNodeUrls(
        from chain: ChainNodeConnectable,
        schemaPredicate: NSPredicate
    ) -> [ConnectionCreationParams] {
        let filteredNodes = chain.nodes.filter { schemaPredicate.evaluate(with: $0.url) }

        let nodes: [ChainNodeModel] =
            switch chain.nodeSwitchStrategy {
            case .roundRobin:
                filteredNodes.sorted(by: { $0.order < $1.order }).rotated(by: roundRobinStart)
            case .uniform:
                filteredNodes.shuffled()
            }

        return nodes.compactMap { nodeUrl(from: $0) }
    }
}

private extension Array {
    func rotated(by offset: Int) -> [Element] {
        guard !isEmpty else { return self }

        let start = offset % count
        return Array(self[start...] + self[..<start])
    }
}
