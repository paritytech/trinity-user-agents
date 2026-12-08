import Foundation
import os
import ChainRegistry
import Foundation_iOS
import FoundationExt
import SDKLogger
import SubstrateSdk

/// One dedicated node socket per core `chain_connect`; socket deaths are reported, never hidden by reconnects.
///
/// Backgrounding alone never closes or probes a socket, so the pool itself gives products no reason to
/// retry against an app about to be suspended; real transport deaths are still reported whenever they
/// happen, including while the app keeps running in the background. On return to the foreground every
/// socket that lived through the background is revalidated: after a long absence all are expired,
/// after a short one each is probed and expired only if silent.
public final class TrUAPIV2SpecConnectionPool: TrUAPIChainConnecting, @unchecked Sendable {
    private static let maximumHopConnections = 16

    public struct ResumePolicy: Sendable {
        /// Background time after which sockets are expired instead of probed.
        public let expiryThreshold: TimeInterval
        public let probeTimeout: TimeInterval

        public init(expiryThreshold: TimeInterval, probeTimeout: TimeInterval) {
            self.expiryThreshold = expiryThreshold
            self.probeTimeout = probeTimeout
        }

        public static let `default` = ResumePolicy(expiryThreshold: 30, probeTimeout: 5)
    }

    fileprivate struct State {
        weak var eventHandler: TrUAPIChainEventHandling?
        var sockets: [UInt32: ChainSocketProtocol] = [:]
        var connectionIds: [ObjectIdentifier: UInt32] = [:]
        var hopConnectionIds: Set<UInt32> = []
        var nextConnectionId: UInt32 = 1
        /// Grows per chain so a reconnect after a dead node lands on the next one.
        var nodeAttempts: [ChainModel.Id: Int] = [:]
        var backgroundedAt: Date?
        /// Tail of the serial chain that keeps background and foreground handling in order.
        var lifecycleTask: Task<Void, Never>?
    }

    public var eventHandler: TrUAPIChainEventHandling? {
        get { state.withLockUnchecked { $0.eventHandler } }
        set { state.withLockUnchecked { $0.eventHandler = newValue } }
    }

    private let chainRegistry: ChainRegistryProtocol
    private let applicationHandler: ApplicationHandlerProtocol
    private let dateProvider: DateProviding
    private let resumePolicy: ResumePolicy
    private let logger: SDKLoggerProtocol
    private let state = OSAllocatedUnfairLock(uncheckedState: State())

    public init(
        chainRegistry: ChainRegistryProtocol,
        applicationHandler: ApplicationHandlerProtocol,
        dateProvider: DateProviding,
        resumePolicy: ResumePolicy = .default,
        logger: SDKLoggerProtocol
    ) {
        self.chainRegistry = chainRegistry
        self.applicationHandler = applicationHandler
        self.dateProvider = dateProvider
        self.resumePolicy = resumePolicy
        self.logger = logger

        applicationHandler.delegate = self
    }

    public func connect(genesisHash: Data) -> UInt32? {
        guard let socket = makeSocket(for: genesisHash) else {
            logger.info("[truapi.chain] chain \(genesisHash.toHex()) has no host-managed connection; unsupported")
            return nil
        }

        guard let connectionId = register(socket, isHop: false) else { return nil }
        logger.info("[truapi.chain] chain connection \(connectionId) dialling \(socket.url)")
        socket.open()
        return connectionId
    }

    public func allowedHopEndpoints(bulletinGenesisHash: Data) -> [String] {
        guard
            bulletinGenesisHash.count == 32,
            let bulletin = chainRegistry.getChain(for: AppConfig.Chains.bulletInChain),
            let genesisHex = bulletin.explicitGenesisHash,
            let genesis = try? Data(hexString: genesisHex),
            genesis == bulletinGenesisHash,
            let apis = bulletin.externalApis?.hop()
        else { return [] }
        return apis.map { $0.url.absoluteString }.filter { Self.hopURL(endpoint: $0) != nil }.sorted()
    }

    public func hopConnect(bulletinGenesisHash: Data, endpoint: String) throws -> UInt32? {
        let allowed = allowedHopEndpoints(bulletinGenesisHash: bulletinGenesisHash)
        guard !allowed.isEmpty else { return nil }
        guard allowed.contains(where: { $0.utf8.elementsEqual(endpoint.utf8) }),
              let url = Self.hopURL(endpoint: endpoint) else {
            throw TrUAPIChainConnectionError.untrustedHopEndpoint
        }

        let transport = ConnectionTransportFactory { [weak self] dialURL in
            dialURL.absoluteString.utf8.elementsEqual(endpoint.utf8)
                && self?.allowedHopEndpoints(bulletinGenesisHash: bulletinGenesisHash).contains {
                    $0.utf8.elementsEqual(endpoint.utf8)
                } == true
        }
        // Open on first send, after Rust has installed its response/close receiver.
        // ChainSocket has no reconnect and its idle-to-connecting transition happens once.
        let socket = ChainSocket(url: url, transportFactory: transport, logger: nil)
        guard let id = register(socket, isHop: true) else {
            throw TrUAPIChainConnectionError.hopConnectionLimitReached
        }
        return id
    }
    public func send(connectionId: UInt32, request: String) throws {
        let (socket, isHop) = state.withLockUnchecked {
            ($0.sockets[connectionId], $0.hopConnectionIds.contains(connectionId))
        }
        guard let socket else {
            throw TrUAPIChainConnectionError.unknownConnection(connectionId)
        }

        if isHop { socket.open() }
        socket.send(text: request)
    }

    public func close(connectionId: UInt32) {
        let (socket, handler) = state.withLockUnchecked { state in
            let handler = state.hopConnectionIds.contains(connectionId) ? state.eventHandler : nil
            return (state.removeSocket(for: connectionId), handler)
        }
        socket?.close()
        handler?.chainDidClose(connectionId: connectionId)
    }

    public func closeAll() {
        let (sockets, hopIds, handler) = state.withLockUnchecked { state in
            let closed = (state.sockets, state.hopConnectionIds, state.eventHandler)
            state.sockets.removeAll()
            state.connectionIds.removeAll()
            state.hopConnectionIds.removeAll()
            return closed
        }

        if !sockets.isEmpty {
            logger.info("[truapi.chain] closing \(sockets.count) chain connections")
        }
        sockets.values.forEach { $0.close() }
        hopIds.forEach { handler?.chainDidClose(connectionId: $0) }
    }
}

extension TrUAPIV2SpecConnectionPool: ChainSocketDelegate {
    public func chainSocketDidOpen(_ socket: ChainSocketProtocol) {
        guard let connectionId = state.withLockUnchecked({ state -> UInt32? in
            guard let id = state.connectionIds[ObjectIdentifier(socket)], !state.hopConnectionIds.contains(id) else {
                return nil
            }
            return id
        }) else {
            return
        }

        logger.info("[truapi.chain] chain connection \(connectionId) open on \(socket.url)")
    }

    public func chainSocket(_ socket: ChainSocketProtocol, didReceive text: String) {
        let (connectionId, handler) = state.withLockUnchecked { state in
            (state.connectionIds[ObjectIdentifier(socket)], state.eventHandler)
        }

        guard let connectionId else { return }
        handler?.chainDidReceiveResponse(connectionId: connectionId, json: text)
    }

    public func chainSocket(_ socket: ChainSocketProtocol, didCloseWith reason: ChainSocketCloseReason) {
        let (connectionId, handler, isHop) = state.withLockUnchecked { state -> (UInt32?, TrUAPIChainEventHandling?, Bool) in
            guard let connectionId = state.connectionIds[ObjectIdentifier(socket)] else {
                return (nil, nil, false)
            }

            let isHop = state.hopConnectionIds.contains(connectionId)
            _ = state.removeSocket(for: connectionId)
            return (connectionId, state.eventHandler, isHop)
        }

        guard let connectionId else { return }

        // HOP responses and close reasons may carry private tickets or payloads.
        if !isHop {
            logger.info("[truapi.chain] \(Self.closeLine(connectionId: connectionId, url: socket.url, reason: reason))")
        }
        handler?.chainDidClose(connectionId: connectionId)
    }
}

extension TrUAPIV2SpecConnectionPool: ApplicationHandlerDelegate {
    public func didReceiveDidEnterBackground(notification _: Notification) {
        enqueueLifecycleEvent { pool in
            await pool.markBackgrounded()
        }
    }

    public func didReceiveWillEnterForeground(notification _: Notification) {
        enqueueLifecycleEvent { pool in
            await pool.revalidateAfterBackground()
        }
    }
}

extension TrUAPIV2SpecConnectionPool {
    /// Waits until every background/foreground notification received so far has been handled.
    func awaitLifecycleEvents() async {
        await state.withLockUnchecked { $0.lifecycleTask }?.value
    }
}

extension TrUAPIV2SpecConnectionPool {
    /// A transport death reads as a failure and anything else as a close, as on the Android host.
    static func closeLine(connectionId: UInt32, url: URL, reason: ChainSocketCloseReason) -> String {
        switch reason {
        case let .transport(error):
            "chain connection \(connectionId) failed on \(url): \(error.map { String(describing: $0) } ?? "transport closed")"
        case .peerClosed,
             .connectTimeout,
             .livenessTimeout,
             .pathLost,
             .resumed:
            "chain connection \(connectionId) closed on \(url): \(reason)"
        }
    }
}

private extension TrUAPIV2SpecConnectionPool {
    static func hopURL(endpoint: String) -> URL? {
        let authority = endpoint.dropFirst(6).prefix {
            $0 != "/" && $0 != "?" && $0 != "#"
        }
        guard
            endpoint.hasPrefix("wss://"),
            !endpoint.unicodeScalars.contains(where: {
                $0 == "\\" || $0.properties.isWhitespace || $0.properties.generalCategory == .control
            }),
            !authority.contains("@"),
            let url = URL(string: endpoint),
            url.scheme == "wss",
            url.user == nil,
            url.password == nil,
            url.fragment == nil,
            let host = url.host,
            !host.isEmpty,
            url.absoluteString.utf8.elementsEqual(endpoint.utf8)
        else {
            return nil
        }
        return url
    }

    func register(_ socket: ChainSocketProtocol, isHop: Bool) -> UInt32? {
        socket.delegate = self
        return state.withLockUnchecked { state in
            guard state.nextConnectionId < UInt32.max,
                  !isHop || state.hopConnectionIds.count < Self.maximumHopConnections else { return nil }
            let id = state.nextConnectionId
            state.nextConnectionId += 1
            state.sockets[id] = socket
            state.connectionIds[ObjectIdentifier(socket)] = id
            if isHop { state.hopConnectionIds.insert(id) }
            return id
        }
    }
    func makeSocket(for genesisHash: Data) -> ChainSocketProtocol? {
        guard let chain = chainRegistry.getChainByGenesis(for: genesisHash.toHex()) else { return nil }

        let attempt = state.withLockUnchecked { $0.takeNodeAttempt(for: chain.chainId) }
        return chainRegistry.makeChainSocket(for: chain.chainId, attempt: attempt)
    }

    // Date reads are async, so each event runs after the previous one to keep background before foreground.
    func enqueueLifecycleEvent(_ handle: @escaping @Sendable (TrUAPIV2SpecConnectionPool) async -> Void) {
        state.withLockUnchecked { state in
            let previous = state.lifecycleTask
            state.lifecycleTask = Task { [weak self] in
                await previous?.value
                guard let self else { return }
                await handle(self)
            }
        }
    }

    func markBackgrounded() async {
        let enteredAt = await dateProvider.read()

        state.withLockUnchecked { state in
            state.backgroundedAt = state.backgroundedAt ?? enteredAt
        }
    }

    func revalidateAfterBackground() async {
        guard let backgroundedAt = state.withLockUnchecked({ $0.backgroundedAt }) else { return }

        let duration = await dateProvider.read().timeIntervalSince(backgroundedAt)

        let sockets = state.withLockUnchecked { state in
            state.backgroundedAt = nil
            return Array(state.sockets.values)
        }

        revalidate(sockets, afterBackground: duration)
    }

    // Socket callbacks re-enter the pool lock, so sockets are touched only outside it.
    func revalidate(_ sockets: [ChainSocketProtocol], afterBackground duration: TimeInterval) {
        guard !sockets.isEmpty else { return }

        if duration >= resumePolicy.expiryThreshold {
            logger.info("[truapi.chain] expiring \(sockets.count) chain sockets after \(Int(duration))s in background")
            sockets.forEach { $0.expire() }
        } else {
            logger.info("[truapi.chain] probing \(sockets.count) chain sockets after \(Int(duration))s in background")
            sockets.forEach { $0.probe(timeout: resumePolicy.probeTimeout) }
        }
    }
}

private extension TrUAPIV2SpecConnectionPool.State {
    mutating func takeNodeAttempt(for chainId: ChainModel.Id) -> Int {
        let attempt = nodeAttempts[chainId, default: 0]
        nodeAttempts[chainId] = attempt + 1
        return attempt
    }

    mutating func removeSocket(for connectionId: UInt32) -> ChainSocketProtocol? {
        guard let socket = sockets.removeValue(forKey: connectionId) else { return nil }
        connectionIds.removeValue(forKey: ObjectIdentifier(socket))
        hopConnectionIds.remove(connectionId)
        return socket
    }
}
