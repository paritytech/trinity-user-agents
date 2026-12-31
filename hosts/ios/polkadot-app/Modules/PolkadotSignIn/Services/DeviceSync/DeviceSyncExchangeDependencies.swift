import Foundation
import FoundationExt
import MessageExchangeKit
import TrUAPIHost

struct DeviceSyncExchangePeer {
    let statementAccountId: Data
    let pairingId: PairingId
    let initialCheckpoint: UInt64?
}

struct DeviceSyncExchangeDependencies {
    let remoteContactResolver: RemoteContactResolving
    let noContactStrategy: any DeviceSyncNoContactStrategyProtocol
    let pairedHosts: any PairedHostsProviding
    let contactRepositoryFactory: ChatContactRepositoryMaking
    let chatRepositoryFactory: ChatRepositoryMaking
    let messageRepositoryFactory: ChatMessageRepositoryMaking
    let removedChatRepositoryFactory: RemovedChatRepositoryMaking
    let contactDataProviderFactory: ChatContactDataProviderMaking
    let messageDataProviderFactory: ChatMessageDataProviderMaking
    /// Own identities whose chats are synced to other devices.
    let ownSignKeyIds: Set<String>
    let contactsStorageService: ContactsLocalStorageServicing
    let notificationsCleaner: PushNotificationsCleaning
    let storageFacade: StorageFacadeProtocol
    let updateIdProvider: DeviceSyncUpdateIdProviding
    let chatStateCollector: DeviceSyncChatStateCollecting
    let chatStateApplier: DeviceSyncChatStateApplying
    let coinageStateCollector: DeviceSyncCoinageStateCollecting
    let coinageStateApplier: DeviceSyncCoinageStateApplying
    /// `nil` keeps the `device-sync-file` use case off for this exchange.
    var fileTransferFactory: (any DeviceSyncFileTransferMaking)?
    var dateProvider: any DateProviding = NowDateProvider()
}

extension DeviceSyncExchangeDependencies {
    func makeIncomingUpdateApplier(
        flow: any DevicePeerConnectionFlowing,
        peerLogger: LoggerProtocol
    ) -> DeviceSyncIncomingUpdateApplier {
        DeviceSyncIncomingUpdateApplier(
            remoteContactResolver: remoteContactResolver,
            noContactStrategy: noContactStrategy,
            contactRepositoryFactory: contactRepositoryFactory,
            chatRepositoryFactory: chatRepositoryFactory,
            messageRepositoryFactory: messageRepositoryFactory,
            removedChatRepositoryFactory: removedChatRepositoryFactory,
            chatStateApplier: chatStateApplier,
            coinageStateApplier: coinageStateApplier,
            flow: flow,
            contactsStorageService: contactsStorageService,
            notificationsCleaner: notificationsCleaner,
            storageFacade: storageFacade,
            peerLogger: peerLogger
        )
    }

    func makeOutgoingChangesCollector() -> DeviceSyncOutgoingChangesCollector {
        DeviceSyncOutgoingChangesCollector(
            contactRepositoryFactory: contactRepositoryFactory,
            messageRepositoryFactory: messageRepositoryFactory,
            removedChatRepositoryFactory: removedChatRepositoryFactory,
            chatStateCollector: chatStateCollector,
            coinageStateCollector: coinageStateCollector,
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
