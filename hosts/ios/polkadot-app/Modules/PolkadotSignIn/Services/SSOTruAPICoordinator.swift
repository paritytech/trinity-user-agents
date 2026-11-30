import Foundation
import Foundation_iOS
import CommonService
import Individuality
import MessageExchangeKit
import StatementStore
import Operation_iOS
import ChainRegistry
import UIKitExt
import TrUAPIHost
import StructuredConcurrency

// MARK: - Coordinator

final class SSOTruAPICoordinator {
    private let ownKeyId: Chat.Contact.Own
    private let serviceFactory: MessageExchageServiceMaking
    private let signerResolver: PeerSessionSignerResolving
    private let chainId: ChainModel.Id
    private let chainRegistry: ChainRegistryProtocol
    private let hostsDataProviderFactory: PolkadotSignInHostDataProviderMaking
    private let hostRepository: AnyDataProviderRepository<PolkadotSignInHost>
    private let runtimeProvider: TrUAPIHostRuntimeProviding
    private let rawSender: PolkadotHostMessageSender<SSORawHostMessage>
    private let messageHandler: SSOTrUAPIMessageHandler
    private let disconnectApplier: SSORemoteDisconnectApplying
    private let rekeyApplier: SSORekeyApplying
    private let logger: LoggerProtocol

    private let state: State

    init(
        ownKeyId: Chat.Contact.Own,
        serviceFactory: MessageExchageServiceMaking,
        signerResolver: PeerSessionSignerResolving,
        runtimeProvider: TrUAPIHostRuntimeProviding,
        makeAccountHolderService: @escaping () throws -> SsoAccountHolderService,
        chainId: ChainModel.Id = AppConfig.Chains.chatChain,
        chainRegistry: ChainRegistryProtocol = ChainRegistryFacade.sharedRegistry,
        hostsDataProviderFactory: PolkadotSignInHostDataProviderMaking = PolkadotSignInHostDataProviderFactory(),
        hostRepositoryFactory: PolkadotSignInHostRepositoryMaking = PolkadotSignInHostRepositoryFactory(),
        rekeyApplier: SSORekeyApplying,
        disconnectApplier: SSORemoteDisconnectApplying = SSORemoteDisconnectApplier(),
        logger: LoggerProtocol = Logger.shared
    ) {
        self.ownKeyId = ownKeyId
        self.serviceFactory = serviceFactory
        self.signerResolver = signerResolver
        self.runtimeProvider = runtimeProvider
        state = State(makeService: makeAccountHolderService, logger: logger)
        self.chainId = chainId
        self.chainRegistry = chainRegistry
        self.hostsDataProviderFactory = hostsDataProviderFactory
        hostRepository = hostRepositoryFactory.createRepository(forFilter: nil)
        self.disconnectApplier = disconnectApplier
        self.rekeyApplier = rekeyApplier
        self.logger = logger

        let sender = PolkadotHostMessageSender<SSORawHostMessage>(logger: logger)
        rawSender = sender

        let requestHandler = SSOTrUAPIRequestHandler(
            sender: sender,
            disconnectApplier: disconnectApplier,
            rekeyApplier: rekeyApplier,
            logger: logger
        )

        let processingContext = SSORequestProcessingContext<SSOTrUAPIRequest>(
            handlers: [requestHandler],
            logger: logger
        )

        messageHandler = SSOTrUAPIMessageHandler(
            processingContext: processingContext,
            logger: logger
        )
    }
}

extension SSOTruAPICoordinator: MessageExchangeSignInHostCoordinating {
    @MainActor
    func setPresentationView(_ view: ControllerBackedProtocol) {
        runtimeProvider.setPresentationView(view)
    }

    func setup() async {
        do {
            let connection = try chainRegistry.getConnectionOrError(for: chainId)

            let service = try serviceFactory.makeService(
                statementStoreConnection: StatementStoreConnection(
                    connection: connection,
                    retryMatcher: StatementSubmitErrorMatcher.retryWhenTimeoutOrNoAllowance(),
                    logger: logger
                ),
                statementSignerResolver: signerResolver,
                delegate: AnyPeerSessionDelegate(self)
            )
            await state.setExchangeService(service)
            await rawSender.setExchangeService(service)

            await subscribeToHosts()
            await startRetellingReplacedKeys()
        } catch {
            logger.error("SSOTruAPICoordinator setup error: \(error)")
        }
    }

    func throttle() async {
        await state.reset()
    }

    func disconnectHost(byAccountId accountId: Data) async throws {
        guard let host = await state.host(forAccountId: accountId) else {
            logger.warning("No host found for accountId \(accountId.toHex())")
            return
        }

        logger.debug("Ending the pairing with host \(host.name)")
        try await endPairing(with: host)

        logger.debug("Removing host \(host.name)")
        let operation = hostRepository.saveOperation({ [] }, { [host.identifier] })
        try await operation.asyncExecute()

        logger.debug("Disconnected host \(host.name)")
    }
}

extension SSOTruAPICoordinator {
    func handleIncomingMessages(
        _ messages: [OpaqueSSORawHostMessage],
        from peer: MessageExchange.Peer,
        completion: @escaping (MessageExchange.ResponseCode) -> Void
    ) async {
        completion(.success)

        if let entry = await state.peer(matching: peer) {
            await handleMessages(messages.map(\.message), from: entry)
        } else if let replaced = await state.replacedHost(matching: peer) {
            await answerOnReplacedKeys(messages.map(\.message), from: replaced)
        } else {
            logger.warning("Missing active host for peer \(peer.accountId.toHex())")
        }
    }

    func handleDidPostMessages(
        _ messages: [OpaqueSSORawHostMessage],
        withError error: Error?
    ) async {
        await rawSender.handleDidPostMessages(messages.map(\.message), withError: error)
    }

    func handleSessionReinitialized(retainedMessageIds: Set<String>) async {
        await rawSender.cancelPendingMessages(excluding: retainedMessageIds)
    }
}

private extension SSOTruAPICoordinator {
    /// The core retires the keys and posts the notice; when it cannot post, the notice goes through this
    /// app's own transport so the host can still be removed.
    func endPairing(with host: PolkadotSignInHost) async throws {
        let runtime = try runtimeProvider.sharedRuntime()
        do {
            try await runtime.disconnectPairedHost(peer: host.pairedSsoPeer)
        } catch {
            logger.warning("Core could not end the pairing with \(host.name), posting the notice itself: \(error)")
            let disconnectBytes = runtime.prepareDisconnectRequest()
            try await rawSender.postMessage(SSORawHostMessage(rawBytes: disconnectBytes), to: host)
        }
    }

    func handleMessages(_ messages: [SSORawHostMessage], from entry: State.Peer) async {
        let runtime: TrUAPIHostRuntime
        do {
            runtime = try runtimeProvider.sharedRuntime()
        } catch {
            logger.error("No runtime to answer host \(entry.host.name): \(error)")
            return
        }

        logger.info("Will handle \(messages.count) raw message(s) for host \(entry.host.name)")

        await messageHandler.handleMessages(
            messages,
            from: entry.host,
            session: SSOPairedSession(runtime: runtime, service: entry.service, peer: entry.host.pairedSsoPeer)
        )
    }

    /// Keys a key change replaced get only what the core answers on them, so no message id is filtered here.
    func answerOnReplacedKeys(_ messages: [SSORawHostMessage], from replaced: PolkadotSignInHost) async {
        for message in messages {
            do {
                let answers = try await runtimeProvider.sharedRuntime()
                    .answerOnReplacedKeys(peer: replaced.pairedSsoPeer, message: message.rawBytes)
                for rawBytes in answers {
                    try await rawSender.postMessage(SSORawHostMessage(rawBytes: rawBytes), to: replaced)
                }
            } catch {
                logger.error("answerOnReplacedKeys error for \(message.messageId): \(error)")
            }
        }
    }

    func subscribeToHosts() async {
        let task = Task { [weak self] in
            guard let self else { return }

            do {
                let sequence = hostsDataProviderFactory.subscribeHosts()

                for try await hosts in sequence {
                    await handleNewHosts(hosts)
                }
            } catch {
                logger.error("Host subscription error: \(error)")
            }
        }
        await state.setHostSubscriptionTask(task)
    }

    func handleNewHosts(_ storedHosts: [PolkadotSignInHost]) async {
        let hosts = await servedHosts(of: storedHosts)
        let replaced = await replacedHosts(of: hosts)
        let requests = Set((hosts + replaced).map(sessionRequest(for:)))

        logger.debug("Setting \(hosts.count) host(s) and \(replaced.count) replaced key(s) to TrUAPI exchange")
        await state.setHosts(hosts, replaced: replaced)
        await state.updateSessionRequests(requests)
        await tellReplacedKeys(await state.takeUntoldReplacedHosts())
    }

    /// The stored hosts to open sessions for, including those whose standing could not be read, so an error
    /// never ends a pairing. A host whose pairing the core ended or moved, say while the app
    /// was stopped before it stored the change, is updated as the core says; a moved one keeps its old keys'
    /// session until the stored move starts the next pass, so it is not left without one if storing fails.
    func servedHosts(of hosts: [PolkadotSignInHost]) async -> [PolkadotSignInHost] {
        var served = [PolkadotSignInHost]()

        for host in hosts {
            let standing: ResponderExit?
            do {
                standing = try await runtimeProvider.sharedRuntime().peerStanding(peer: host.pairedSsoPeer)
            } catch {
                logger.error("Failed to read the standing of host \(host.name): \(error)")
                served.append(host)
                continue
            }

            switch standing {
            case .none, .subscriptionEnded:
                served.append(host)
            case let .rekeyed(device):
                await rekeyApplier.applyRekey(from: host, to: device)
                served.append(host)
            case .peerDisconnected, .expired, .revoked:
                logger.info("Pairing with host \(host.name) ended; running teardown")
                await disconnectApplier.applyDisconnect(from: host)
            }
        }

        return served
    }

    func sessionRequest(for host: PolkadotSignInHost) -> MessageExchange.SessionRequest {
        MessageExchange.SessionRequest(
            own: ownKeyId.toMessageExchangeOwn(),
            peer: .init(
                accountId: host.accountId,
                publicKey: host.publicKey,
                pin: nil,
                devices: []
            )
        )
    }

    /// Every key the hosts' pairings moved away from, on which a pairing host that was away
    /// learns its keys were replaced.
    func replacedHosts(of hosts: [PolkadotSignInHost]) async -> [PolkadotSignInHost] {
        var replacedHosts = [PolkadotSignInHost]()

        for host in hosts {
            do {
                let replacedPeers = try await runtimeProvider.sharedRuntime().replacedPeers(peer: host.pairedSsoPeer)
                replacedHosts += replacedPeers.map(host.onKeys(of:))
            } catch {
                logger.error("Failed to read the replaced keys of host \(host.name): \(error)")
            }
        }

        return replacedHosts
    }

    /// A `Disconnected` statement expires, so replaced keys are told again well before it does.
    func startRetellingReplacedKeys() async {
        let task = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: SSOTruAPICoordinator.replacedKeysRetellInterval)
                guard let self, !Task.isCancelled else { return }
                await tellReplacedKeys(await state.retakeAllReplacedHosts())
            }
        }
        await state.setRetellTask(task)
    }

    func tellReplacedKeys(_ replacedHosts: [PolkadotSignInHost]) async {
        guard !replacedHosts.isEmpty else { return }

        let disconnectBytes: Data
        do {
            disconnectBytes = try runtimeProvider.sharedRuntime().prepareDisconnectRequest()
        } catch {
            logger.error("Failed to prepare the disconnect for replaced keys: \(error)")
            return
        }

        for replaced in replacedHosts {
            Task { [weak self] in
                guard let self else { return }
                do {
                    try await rawSender.postMessage(SSORawHostMessage(rawBytes: disconnectBytes), to: replaced)
                } catch {
                    await state.forgetReplacedHostTold(replaced)
                    logger.error("Failed to disconnect replaced keys of host \(replaced.name): \(error)")
                }
            }
        }
    }
}

// MARK: - State

private extension SSOTruAPICoordinator {
    /// Half the seven days an SSO statement lives, as the core retells keys it replaced.
    static let replacedKeysRetellInterval: Duration = .seconds(7 * 24 * 60 * 60 / 2)
}

private extension SSOTruAPICoordinator {
    actor State {
        struct Peer {
            let host: PolkadotSignInHost
            let service: SsoAccountHolderService
        }

        private let makeService: () throws -> SsoAccountHolderService
        private let logger: LoggerProtocol
        private var hostsByAccountId = [Data: PolkadotSignInHost]()
        private var replacedHostsByAccountId = [Data: PolkadotSignInHost]()
        private var toldReplacedAccountIds = Set<Data>()
        private var exchangeService: AnyMessageExchangeService<OpaqueSSORawHostMessage>?
        private var peersByAccountId = [Data: Peer]()
        private var hostSubscriptionTask: Task<Void, Never>?
        private var retellTask: Task<Void, Never>?

        init(makeService: @escaping () throws -> SsoAccountHolderService, logger: LoggerProtocol) {
            self.makeService = makeService
            self.logger = logger
        }

        func host(forAccountId accountId: Data) -> PolkadotSignInHost? {
            hostsByAccountId[accountId]
        }

        func peer(matching peer: MessageExchange.Peer) -> Peer? {
            guard let host = hostsByAccountId[peer.accountId], host.publicKey == peer.publicKey else {
                return nil
            }
            if let entry = peersByAccountId[peer.accountId] {
                return entry
            }
            do {
                let entry = try Peer(host: host, service: makeService())
                peersByAccountId[peer.accountId] = entry
                return entry
            } catch {
                logger.error("SSO binding failed for \(host.name): \(error)")
                return nil
            }
        }

        func setExchangeService(_ value: AnyMessageExchangeService<OpaqueSSORawHostMessage>?) {
            exchangeService = value
        }

        func replacedHost(matching peer: MessageExchange.Peer) -> PolkadotSignInHost? {
            guard let replaced = replacedHostsByAccountId[peer.accountId], replaced.publicKey == peer.publicKey else {
                return nil
            }
            return replaced
        }

        /// The replaced keys not yet told they are disconnected, counted as told from now.
        func takeUntoldReplacedHosts() -> [PolkadotSignInHost] {
            let untold = replacedHostsByAccountId.values.filter { !toldReplacedAccountIds.contains($0.accountId) }
            toldReplacedAccountIds.formUnion(untold.map(\.accountId))
            return untold
        }

        func retakeAllReplacedHosts() -> [PolkadotSignInHost] {
            toldReplacedAccountIds.removeAll()
            return takeUntoldReplacedHosts()
        }

        func setRetellTask(_ value: Task<Void, Never>?) {
            retellTask?.cancel()
            retellTask = value
        }

        func forgetReplacedHostTold(_ replaced: PolkadotSignInHost) {
            toldReplacedAccountIds.remove(replaced.accountId)
        }

        func setHosts(_ hosts: [PolkadotSignInHost], replaced: [PolkadotSignInHost]) {
            replacedHostsByAccountId = replaced.reduce(into: [:]) { $0[$1.accountId] = $1 }
            hostsByAccountId = hosts.reduce(into: [:]) { $0[$1.accountId] = $1 }
            peersByAccountId = peersByAccountId.reduce(into: [:]) { peers, entry in
                if let host = hostsByAccountId[entry.key], host.publicKey == entry.value.host.publicKey {
                    peers[entry.key] = Peer(host: host, service: entry.value.service)
                }
            }
        }

        func setHostSubscriptionTask(_ value: Task<Void, Never>?) {
            hostSubscriptionTask = value
        }

        func updateSessionRequests(_ requests: Set<MessageExchange.SessionRequest>) {
            exchangeService?.updateSessions(requests)
        }

        func reset() {
            exchangeService?.updateSessions([])
            peersByAccountId = [:]
            replacedHostsByAccountId = [:]
            hostSubscriptionTask?.cancel()
            hostSubscriptionTask = nil
            retellTask?.cancel()
            retellTask = nil
        }
    }
}
