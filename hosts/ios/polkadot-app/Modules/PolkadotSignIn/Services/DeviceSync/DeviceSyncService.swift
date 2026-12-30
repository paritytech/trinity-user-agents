import Foundation
import Algorithms
import CryptoKit
import SubstrateSdk
import StatementStore
import MessageExchangeKit
import AsyncExtensions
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

    private var peerEngines = [AccountId: (pairingId: PairingId, engine: any DeviceSyncPeerEngining)]()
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
        let engines = peerEngines.values.map(\.engine)
        peerEngines.removeAll()
        await dispose(engines)
    }

    func handleHostsUpdate(_ hosts: [PairedHost]) async {
        let supported = hosts.filter {
            $0.peer.statementAccountId != ownStatementAccountId && $0.metadata.supportsDeviceSyncSession
        }
        let activeIds = Set(supported.map(\.pairingId))
        let removed = peerEngines.filter { !activeIds.contains($0.value.pairingId) }
        for accountId in removed.keys {
            logger.debug("Removing sync peer engine for device \(accountId.toHex())")
            peerEngines[accountId] = nil
        }
        let (newHosts, replacements) = supported.filter { peerEngines[$0.peer.statementAccountId] == nil }
            .partitioned { removed[$0.peer.statementAccountId] != nil }

        async let removal: Void = dispose(removed.values.map(\.engine))
        await startPeerEngines(for: newHosts)
        await removal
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

    func startPeerEngines(for hosts: [PairedHost]) async {
        for host in hosts {
            guard !Task.isCancelled else { return }
            await startPeerEngine(for: host)
        }
    }

    func startPeerEngine(for host: PairedHost) async {
        let peerAccountId = host.peer.statementAccountId
        let peerLogger = TaggedLogger(
            tag: "DeviceSync:\(peerAccountId.toHex().prefix(8))",
            logger: logger
        )
        let componentFactory = makeComponentFactory(for: host.peer, peerLogger: peerLogger)
        let sessionDelegate = DeviceSyncPeerSessionDelegate(peerLogger: peerLogger)
        let contextFactory = DeviceSyncPeerEngineContextFactory(
            componentFactory: componentFactory,
            sessionDelegate: sessionDelegate,
            pairedHosts: pairedHosts,
            pairingId: host.pairingId,
            restartDelayPolicy: restartDelayPolicy,
            peerLogger: peerLogger
        )
        let engine = peerEngineFactory(peerAccountId, contextFactory)

        peerEngines[peerAccountId] = (host.pairingId, engine)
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
            exchangeFactory: { [weak self] peer, flow, failureHandler in
                guard let self else {
                    throw DeviceSyncPeerEngineError.dependenciesUnavailable
                }
                return await makeExchange(
                    peer: peer,
                    flow: flow,
                    peerLogger: peerLogger,
                    failureHandler: failureHandler
                )
            }
        )
    }

    func makeExchange(
        peer: DeviceSyncExchangePeer,
        flow: any DevicePeerConnectionFlowing,
        peerLogger: LoggerProtocol,
        failureHandler: @escaping @Sendable (DeviceSyncConnectionFailure) async -> Void
    ) -> DeviceSyncExchange {
        DeviceSyncExchange(
            peer: peer,
            flow: flow,
            dependencies: exchangeDependencies,
            peerLogger: peerLogger,
            behavior: .init(),
            handlers: .init(failure: failureHandler)
        )
    }

    func determineSyncRole(peerAccountId: Data) -> CallRole {
        // Deterministic role: device with lexicographically smaller account ID initiates
        ownStatementAccountId.lexicographicallyPrecedes(peerAccountId)
            ? .initiator
            : .acceptor
    }
}
