import Foundation
import FoundationExt
import StatementStore
import ChainRegistry
import Coinage
import KeyDerivation

/// What the new phone's transfer screen drives; built when the screen opens and released with it.
struct DeviceTransferReceiverServices {
    let coordinator: DeviceTransferReceiverCoordinating
    let installationService: ActiveInstallationServicing
    let installationConfiguration: ActiveInstallationConfiguration
    let discoveryConfiguration: DeviceTransferDiscoveryConfiguration
}

protocol DeviceTransferReceiverServicesMaking {
    func makeReceiverServices(core: DeviceTransferCore) throws -> DeviceTransferReceiverServices
}

/// What the old phone's transfer screens drive; built per use and released with them.
struct DeviceTransferSenderServices {
    let coordinator: DeviceTransferSenderCoordinating
    let installationService: ActiveInstallationServicing
    let installationConfiguration: ActiveInstallationConfiguration
}

protocol DeviceTransferSenderServicesMaking {
    /// Without a core the transfer carries no NFT data.
    func makeSenderServices(core: DeviceTransferCore?) throws -> DeviceTransferSenderServices
}

/// Builds the transfer services the same way device sync builds its own, without a `ServiceCoordinator`:
/// the transfer screens run before the dashboard.
struct DeviceTransferServicesFactory {
    let statusStore: InstallationStatusStoring
    let logger: LoggerProtocol
    var issueDiagnostics: DeviceTransferIssueDiagnostics = .makeDefault()
}

extension DeviceTransferServicesFactory: DeviceTransferReceiverServicesMaking {
    func makeReceiverServices(core: DeviceTransferCore) throws -> DeviceTransferReceiverServices {
        let installationFactory = ActiveInstallationServiceFactory(
            statusStore: statusStore,
            logger: logger,
            stopDiagnostic: issueDiagnostics.installationStopped
        )
        let installationConfiguration = try installationFactory.makeConfiguration()
        let installationService = installationFactory.makeService()
        let ownSignKeyId = try Chat.Contact.Own.main().signKeyId
        let runFactory = try makeRunFactory(
            connection: installationConfiguration.connection,
            ownSignKeyId: ownSignKeyId,
            core: core
        )

        let coordinator = DeviceTransferReceiverCoordinator(
            publisher: DeviceTransferRequestPublisher(
                keyScheduleFactory: makeKeyScheduleFactory(),
                deviceInfo: .current()
            ),
            installationObserver: installationService,
            runFactory: runFactory,
            finalizer: DeviceTransferFinalizer(
                installationPublisher: installationService,
                processedStore: DeviceTransferProcessedCoreDataStore(storageFacade: UserDataStorageFacade.shared),
                checkpointStore: DeviceTransferCheckpointStore(),
                installationRepository: CoinageInstallationCoreDataRepository(storageFacade: UserDataStorageFacade
                    .shared),
                settings: DeviceTransferFinalizerSettings(
                    publishFailureDiagnostic: issueDiagnostics.finalizePublishFailed
                ),
                logger: logger
            ),
            logger: logger
        )

        return DeviceTransferReceiverServices(
            coordinator: coordinator,
            installationService: installationService,
            installationConfiguration: installationConfiguration,
            discoveryConfiguration: DeviceTransferDiscoveryConfiguration(
                connection: installationConfiguration.connection,
                signer: installationConfiguration.signer
            )
        )
    }
}

extension DeviceTransferServicesFactory: DeviceTransferSenderServicesMaking {
    func makeSenderServices(core: DeviceTransferCore?) throws -> DeviceTransferSenderServices {
        let installationFactory = ActiveInstallationServiceFactory(
            statusStore: statusStore,
            logger: logger,
            stopDiagnostic: issueDiagnostics.installationStopped
        )
        let installationConfiguration = try installationFactory.makeConfiguration()
        let ownSignKeyId = try Chat.Contact.Own.main().signKeyId

        let coordinator = try DeviceTransferSenderCoordinator(
            runFactory: makeRunFactory(
                connection: installationConfiguration.connection,
                ownSignKeyId: ownSignKeyId,
                core: core
            ),
            processedStore: DeviceTransferProcessedCoreDataStore(storageFacade: UserDataStorageFacade.shared),
            dateProvider: NowDateProvider(),
            logger: logger
        )

        return DeviceTransferSenderServices(
            coordinator: coordinator,
            installationService: installationFactory.makeService(),
            installationConfiguration: installationConfiguration
        )
    }
}

enum DeviceTransferServicesError: Error {
    case attachmentStoreUnavailable
}

private extension DeviceTransferServicesFactory {
    func makeKeyScheduleFactory() -> DeviceTransferKeyScheduleMaking {
        DeviceTransferKeyScheduleFactory(entropyManager: RootEntropyManager.shared)
    }

    func makeRunFactory(
        connection: StatementStoreConnecting,
        ownSignKeyId: String,
        core: DeviceTransferCore?
    ) throws -> DeviceTransferRunMaking {
        let turnService = TURNCredentialsService(
            requestFactory: TURNCredentialsRequestFactory(),
            tokenProvider: JWTTokenManager.shared
        )
        let clientDependencies = try makeClientDependencies(ownSignKeyId: ownSignKeyId, core: core)

        return DeviceTransferRunFactory(
            configuration: DeviceTransferRunConfiguration(
                connection: connection,
                signerManager: ChatSignerManager(),
                ownSignKeyId: ownSignKeyId,
                connectionDiagnostic: issueDiagnostics.connectionFailed
            ),
            keyScheduleFactory: makeKeyScheduleFactory(),
            clientFactory: DeviceTransferClientFactory(dependencies: clientDependencies),
            webRTC: (WebRTCConfigFactory(turnService: turnService), WebRTCPeerConnectionFactoryProvider.make()),
            logger: logger
        )
    }

    func makeClientDependencies(
        ownSignKeyId: String,
        core: DeviceTransferCore?
    ) throws -> DeviceTransferClientDependencies {
        guard let uploadsStore = AttachmentStore.uploads(), let downloadsStore = AttachmentStore.dowloads() else {
            throw DeviceTransferServicesError.attachmentStoreUnavailable
        }

        let facade = UserDataStorageFacade.shared
        let storage = DeviceSyncServiceStorageDependencies()
        let remoteContactResolver = RemoteContactOperationFactory()

        return DeviceTransferClientDependencies(
            core: core,
            storageFacade: facade,
            collector: DeviceSyncOutgoingChangesCollector(
                deviceRepositoryFactory: storage.deviceRepositoryFactory,
                contactRepositoryFactory: storage.contactRepositoryFactory,
                messageRepositoryFactory: storage.messageRepositoryFactory,
                removedChatRepositoryFactory: storage.removedChatRepositoryFactory,
                chatStateCollector: DeviceSyncChatStateCollector(databaseService: facade.databaseService),
                coinageStateCollector: DeviceSyncCoinageStateCollector(databaseService: facade.databaseService),
                ownSignKeyIds: [ownSignKeyId]
            ),
            remoteContactResolver: remoteContactResolver,
            noContactStrategy: DeviceSyncRetryOnceNoContactStrategy(),
            chatStateApplier: DeviceSyncChatStateApplier(
                databaseService: facade.databaseService,
                remoteContactResolver: remoteContactResolver,
                orderAllocator: FileChatMessageOrderAllocator.shared,
                logger: logger
            ),
            coinageStateApplier: DeviceSyncCoinageStateApplier(
                databaseService: facade.databaseService,
                coinKeyDeriver: CoinKeypairFactory(entropyManager: RootEntropyManager.shared),
                transferStateStore: TransferStateCoreDataStore(storageFacade: facade),
                logger: logger
            ),
            contactsStorageService: ContactsLocalStorageService(),
            notificationsCleaner: PushNotificationsCleaner(storageFacade: facade),
            checkpointStore: DeviceTransferCheckpointStore(),
            retryStrategy: DeviceTransferRetryUpdateStrategy(),
            deviceKeyManager: DeviceEncryptionKeyManager.shared,
            updateIdProvider: DeviceSyncUpdateIdProvider(),
            dateProvider: NowDateProvider(),
            fileLocator: DeviceSyncFileLocator(
                messageRepositoryFactory: storage.messageRepositoryFactory,
                uploadsStore: uploadsStore,
                downloadsStore: downloadsStore,
                logger: logger
            ),
            downloadsStore: downloadsStore,
            issueDiagnostics: issueDiagnostics,
            logger: logger
        )
    }
}
