import Foundation
import Algorithms
import CryptoKit
import SubstrateSdk
import StatementStore
import MessageExchangeKit
import AsyncExtensions
import Operation_iOS
import OperationExt
import FoundationExt
import Products
import Coinage
import KeyDerivation
import TrUAPIHost
@preconcurrency import WebRTC

protocol DeviceSyncServicing {
    func setup(configuration: DeviceSyncServiceConfiguration) async
    func throttle() async
}

struct DeviceSyncServiceConfiguration {
    let connection: StatementStoreConnecting
    let signerManager: StatementStoreSignerManaging
    let encryptionManager: MessageExchangeEncryptionManaging
    let ownSignKeyId: String
    let ownEncryptionKeyId: String
}

actor DeviceSyncService {
    typealias PeerEngineFactory = (
        Data,
        any DeviceSyncPeerEngineContextMaking
    ) -> any DeviceSyncPeerEngining

    private let ownStatementAccountId: Data
    private let pairedHosts: any PairedHostsProviding
    private let configFactory: WebRTCConfigMaking
    private let peerConnectionFactory: RTCPeerConnectionFactory
    private let restartDelayPolicy: DeviceSyncRestartDelayPolicy
    private let logger: LoggerProtocol
    private let exchangeDependencies: DeviceSyncExchangeDependencies
    private let peerEngineFactory: PeerEngineFactory

    private var peerEngines = [PairedSsoPeer: any DeviceSyncPeerEngining]()
    private var deviceSubscriptionTask: Task<Void, Never>?

    private var configuration: DeviceSyncServiceConfiguration?

    init(
        ownStatementAccountId: Data,
        ownSignKeyIds: Set<String>,
        pairedHosts: any PairedHostsProviding,
        configFactory: WebRTCConfigMaking,
        peerConnectionFactory: RTCPeerConnectionFactory = WebRTCPeerConnectionFactoryProvider.make(),
        remoteContactResolver: RemoteContactResolving = RemoteContactOperationFactory(),
        storageDependencies: DeviceSyncServiceStorageDependencies = .init(),
        contactsStorageService: ContactsLocalStorageServicing = ContactsLocalStorageService(),
        notificationsCleaner: PushNotificationsCleaning = PushNotificationsCleaner(
            storageFacade: UserDataStorageFacade.shared
        ),
        storageFacade: StorageFacadeProtocol = UserDataStorageFacade.shared,
        updateIdProvider: DeviceSyncUpdateIdProviding = DeviceSyncUpdateIdProvider(),
        restartDelayPolicy: DeviceSyncRestartDelayPolicy = DeviceSyncRestartDelayPolicy(),
        fileTransferFactory: (any DeviceSyncFileTransferMaking)? = nil,
        logger: LoggerProtocol = Logger.shared,
        peerEngineFactory: @escaping PeerEngineFactory = { peerAccountId, contextFactory in
            DeviceSyncPeerEngine(
                peerStatementAccountId: peerAccountId,
                contextFactory: contextFactory
            )
        }
    ) {
        self.ownStatementAccountId = ownStatementAccountId
        self.pairedHosts = pairedHosts
        self.configFactory = configFactory
        self.peerConnectionFactory = peerConnectionFactory
        self.restartDelayPolicy = restartDelayPolicy
        self.logger = logger
        exchangeDependencies = DeviceSyncExchangeDependencies(
            remoteContactResolver: remoteContactResolver,
            noContactStrategy: DeviceSyncRetryOnceNoContactStrategy(),
            pairedHosts: pairedHosts,
            contactRepositoryFactory: storageDependencies.contactRepositoryFactory,
            chatRepositoryFactory: storageDependencies.chatRepositoryFactory,
            messageRepositoryFactory: storageDependencies.messageRepositoryFactory,
            removedChatRepositoryFactory: storageDependencies.removedChatRepositoryFactory,
            contactDataProviderFactory: ChatContactDataProviderFactory(
                repositoryFactory: storageDependencies.contactRepositoryFactory,
                logger: logger
            ),
            messageDataProviderFactory: ChatMessageDataProviderFactory(
                repositoryFactory: storageDependencies.messageRepositoryFactory,
                logger: logger
            ),
            ownSignKeyIds: ownSignKeyIds,
            contactsStorageService: contactsStorageService,
            notificationsCleaner: notificationsCleaner,
            storageFacade: storageFacade,
            updateIdProvider: updateIdProvider,
            chatStateCollector: DeviceSyncChatStateCollector(databaseService: storageFacade.databaseService),
            chatStateApplier: DeviceSyncChatStateApplier(
                databaseService: storageFacade.databaseService,
                remoteContactResolver: remoteContactResolver,
                logger: logger
            ),
            coinageStateCollector: DeviceSyncCoinageStateCollector(databaseService: storageFacade.databaseService),
            coinageStateApplier: DeviceSyncCoinageStateApplier(
                databaseService: storageFacade.databaseService,
                coinKeyDeriver: CoinKeypairFactory(entropyManager: RootEntropyManager.shared),
                transferStateStore: TransferStateCoreDataStore(storageFacade: storageFacade),
                logger: logger
            ),
            fileTransferFactory: fileTransferFactory
        )
        self.peerEngineFactory = peerEngineFactory
    }

    deinit {
        logger.debug("Deinit")
    }
}

// MARK: - DeviceSyncServicing

extension DeviceSyncService: DeviceSyncServicing {
    func setup(configuration: DeviceSyncServiceConfiguration) async {
        guard !Task.isCancelled else { return }

        let previous = deviceSubscriptionTask
        previous?.cancel()
        deviceSubscriptionTask = Task { [weak self] in
            await previous?.value
            guard !Task.isCancelled else { return }
            await self?.runDeviceSubscription(configuration: configuration)
        }
    }

    func throttle() async {
        deviceSubscriptionTask?.cancel()
        await deviceSubscriptionTask?.value
    }
}

// MARK: - Device Observation

private extension DeviceSyncService {
    func runDeviceSubscription(configuration: DeviceSyncServiceConfiguration) async {
        self.configuration = configuration
        for await hosts in pairedHosts.observeHosts() {
            guard !Task.isCancelled else { break }
            await handleHostsUpdate(hosts)
        }

        self.configuration = nil
        let engines = Array(peerEngines.values)
        peerEngines.removeAll()
        await dispose(engines)
    }

    func handleHostsUpdate(_ hosts: [PairedHost]) async {
        let peers = hosts
            .filter { $0.peer.statementAccountId != ownStatementAccountId && $0.metadata.supportsDeviceSyncSession }
            .map(\.peer)
        let syncedPeers = Set(peers)

        let removedEngines = peerEngines.filter { !syncedPeers.contains($0.key) }
        for peer in removedEngines.keys {
            logger.debug("Removing sync peer engine for device \(peer.statementAccountId.toHex())")
            peerEngines[peer] = nil
        }
        let removedAccountIds = Set(removedEngines.keys.map(\.statementAccountId))
        let (newPeers, replacements) = peers.filter { peerEngines[$0] == nil }
            .partitioned { removedAccountIds.contains($0.statementAccountId) }
        let keptAccountIds = Set(peers.map(\.statementAccountId)).subtracting(removedAccountIds)

        async let removal: Void = dispose(Array(removedEngines.values))
        await startPeerEngines(for: newPeers)
        await removal
        await forgetCheckpoints(except: keptAccountIds)
        await startPeerEngines(for: replacements)
    }

    func dispose(_ engines: [any DeviceSyncPeerEngining]) async {
        await withTaskGroup(of: Void.self) { group in
            for engine in engines {
                group.addTask {
                    await engine.dispose()
                }
            }
        }
    }

    func forgetCheckpoints(except keptAccountIds: Set<AccountId>) async {
        do {
            let repository = checkpointRepository
            let keptIds = Set(keptAccountIds.map { $0.toHex() })
            let forgottenIds = try await repository
                .fetchAllOperation(with: .init())
                .asyncExecute()
                .map(\.identifier)
                .filter { !keptIds.contains($0) }
            guard !forgottenIds.isEmpty else { return }
            try await repository.saveOperation({ [] }, { forgottenIds }).asyncExecute()
        } catch {
            logger.error("Failed to forget device sync checkpoints: \(error)")
        }
    }

    func startPeerEngines(for peers: [PairedSsoPeer]) async {
        for peer in peers {
            guard !Task.isCancelled else { return }
            await startPeerEngine(for: peer)
        }
    }

    func startPeerEngine(for peer: PairedSsoPeer) async {
        let peerAccountId = peer.statementAccountId
        let peerLogger = TaggedLogger(
            tag: "DeviceSync:\(peerAccountId.toHex().prefix(8))",
            logger: logger
        )
        let componentFactory = makeComponentFactory(for: peer, peerLogger: peerLogger)
        let sessionDelegate = DeviceSyncPeerSessionDelegate(peerLogger: peerLogger)
        let persistedOfferId: String?
        do {
            persistedOfferId = try await fetchCheckpoint(of: peerAccountId)?.lastSyncOfferId
        } catch {
            peerLogger.error("Failed to read the last sync offer id: \(error)")
            persistedOfferId = nil
        }
        let contextFactory = DeviceSyncPeerEngineContextFactory(
            componentFactory: componentFactory,
            sessionDelegate: sessionDelegate,
            persistedOfferId: persistedOfferId,
            offerIdPersistenceHandler: makeOfferIdPersistenceHandler(for: peerAccountId),
            restartDelayPolicy: restartDelayPolicy,
            peerLogger: peerLogger
        )
        let engine = peerEngineFactory(peerAccountId, contextFactory)

        guard !Task.isCancelled else {
            await engine.dispose()
            return
        }

        peerEngines[peer] = engine
        peerLogger.debug("Starting peer engine")
        await engine.start()
    }

    func makeComponentFactory(
        for peer: PairedSsoPeer,
        peerLogger: LoggerProtocol
    ) -> DeviceSyncPeerComponentFactory {
        let role = determineSyncRole(peerAccountId: peer.statementAccountId)
        let configFactory = configFactory
        let peerConnectionFactory = peerConnectionFactory
        let sessionFactory = DeviceSyncSessionFactory(peerLogger: peerLogger)

        return DeviceSyncPeerComponentFactory(
            sessionFactory: { [weak self] delegate, offerIdHandler in
                guard let self, let configuration = await configuration else {
                    throw DeviceSyncPeerEngineError.dependenciesUnavailable
                }
                return try await sessionFactory.makeSession(
                    peer: peer,
                    configuration: configuration,
                    role: role,
                    delegate: delegate,
                    offerIdHandler: offerIdHandler
                )
            },
            flowFactory: { session in
                DevicePeerConnectionFlow(
                    signaler: session,
                    role: role,
                    configFactory: configFactory,
                    peerConnectionFactory: peerConnectionFactory,
                    peerLogger: peerLogger
                )
            },
            exchangeFactory: { [weak self] flow, failureHandler in
                guard let self else {
                    throw DeviceSyncPeerEngineError.dependenciesUnavailable
                }
                return try await makeExchange(
                    for: peer.statementAccountId,
                    flow: flow,
                    peerLogger: peerLogger,
                    failureHandler: failureHandler
                )
            }
        )
    }

    func makeExchange(
        for peerAccountId: Data,
        flow: any DevicePeerConnectionFlowing,
        peerLogger: LoggerProtocol,
        failureHandler: @escaping @Sendable (DeviceSyncConnectionFailure) async -> Void
    ) async throws -> DeviceSyncExchange {
        try await DeviceSyncExchange(
            peer: .init(
                statementAccountId: peerAccountId,
                initialCheckpoint: fetchCheckpoint(of: peerAccountId)?.outgoingUpdateTime
            ),
            flow: flow,
            dependencies: exchangeDependencies,
            peerLogger: peerLogger,
            behavior: .init(),
            handlers: .init(failure: failureHandler)
        )
    }

    var checkpointRepository: AnyDataProviderRepository<Chat.DeviceSyncCheckpoint> {
        exchangeDependencies.storageFacade.createRepository(mapper: DeviceSyncCheckpointMapper().eraseType())
            .eraseType()
    }

    func fetchCheckpoint(of peerAccountId: Data) async throws -> Chat.DeviceSyncCheckpoint? {
        try await checkpointRepository
            .fetchOperation(by: peerAccountId.toHex(), options: .init())
            .asyncExecute()
    }

    func persistLastSyncOfferId(_ offerId: String, for peerAccountId: Data) async throws {
        let update = Chat.LastSyncOfferIdUpdate(
            statementAccountId: peerAccountId,
            lastSyncOfferId: offerId
        )

        let repository = exchangeDependencies.storageFacade.createRepository(
            mapper: LastSyncOfferIdMapper().eraseType()
        )
        try await repository.saveOperation({ [update] }, { [] }).asyncExecute()
    }

    func determineSyncRole(peerAccountId: Data) -> CallRole {
        // Deterministic role: device with lexicographically smaller account ID initiates
        ownStatementAccountId.lexicographicallyPrecedes(peerAccountId)
            ? .initiator
            : .acceptor
    }
}

extension DeviceSyncService {
    /// Test seam for verifying durable offer-id persistence without constructing WebRTC resources.
    func makeOfferIdPersistenceHandler(
        for peerAccountId: Data
    ) -> @Sendable (String) async throws -> Void {
        { [weak self] offerId in
            guard let self else {
                throw DeviceSyncPeerEngineError.dependenciesUnavailable
            }
            try await persistLastSyncOfferId(offerId, for: peerAccountId)
        }
    }
}
