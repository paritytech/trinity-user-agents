import Foundation
import MessageExchangeKit

struct DeviceSyncExchangePeer {
    let statementAccountId: Data
    let initialCheckpoint: UInt64?
}

struct DeviceSyncExchangeDependencies {
    let remoteContactResolver: RemoteContactResolving
    let deviceRepositoryFactory: LocalDeviceRepositoryMaking
    let contactRepositoryFactory: ChatContactRepositoryMaking
    let chatRepositoryFactory: ChatRepositoryMaking
    let messageRepositoryFactory: ChatMessageRepositoryMaking
    let removedChatRepositoryFactory: RemovedChatRepositoryMaking
    let outgoingUpdateTimeRepositoryFactory: OutgoingUpdateTimeRepositoryMaking
    let contactDataProviderFactory: ChatContactDataProviderMaking
    let messageDataProviderFactory: ChatMessageDataProviderMaking
    /// Own identities whose chats are synced to other devices.
    let ownSignKeyIds: Set<String>
    let contactsStorageService: ContactsLocalStorageServicing
    let notificationsCleaner: PushNotificationsCleaning
    let storageFacade: StorageFacadeProtocol
    let updateIdProvider: DeviceSyncUpdateIdProviding
}

extension DeviceSyncExchangeDependencies {
    func makeIncomingUpdateApplier(
        flow: any DeviceSyncPeerConnectionFlowing,
        peerLogger: LoggerProtocol
    ) -> DeviceSyncIncomingUpdateApplier {
        DeviceSyncIncomingUpdateApplier(
            remoteContactResolver: remoteContactResolver,
            contactRepositoryFactory: contactRepositoryFactory,
            chatRepositoryFactory: chatRepositoryFactory,
            messageRepositoryFactory: messageRepositoryFactory,
            removedChatRepositoryFactory: removedChatRepositoryFactory,
            flow: flow,
            contactsStorageService: contactsStorageService,
            notificationsCleaner: notificationsCleaner,
            storageFacade: storageFacade,
            peerLogger: peerLogger
        )
    }

    func makeOutgoingChangesCollector() -> DeviceSyncOutgoingChangesCollector {
        DeviceSyncOutgoingChangesCollector(
            deviceRepositoryFactory: deviceRepositoryFactory,
            contactRepositoryFactory: contactRepositoryFactory,
            messageRepositoryFactory: messageRepositoryFactory,
            removedChatRepositoryFactory: removedChatRepositoryFactory,
            ownSignKeyIds: ownSignKeyIds
        )
    }
}

struct DeviceSyncExchangeBehavior {
    let ackTimeout: Duration
    let sleep: DeviceSyncSleep
    let entityChunker: DeviceSyncEntityChunker

    init(
        ackTimeout: Duration = DeviceSyncExchange.defaultAckTimeout,
        sleep: @escaping DeviceSyncSleep = liveDeviceSyncSleep,
        entityChunker: DeviceSyncEntityChunker = .init()
    ) {
        self.ackTimeout = ackTimeout
        self.sleep = sleep
        self.entityChunker = entityChunker
    }
}

struct DeviceSyncExchangeHandlers {
    let failure: @Sendable (DeviceSyncConnectionFailure) async -> Void

    init(
        failure: @escaping @Sendable (DeviceSyncConnectionFailure) async -> Void
    ) {
        self.failure = failure
    }
}
