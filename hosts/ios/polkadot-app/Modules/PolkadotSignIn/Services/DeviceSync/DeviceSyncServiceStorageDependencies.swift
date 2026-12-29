struct DeviceSyncServiceStorageDependencies {
    let checkpointRepositoryFactory: DeviceSyncCheckpointRepositoryMaking
    let contactRepositoryFactory: ChatContactRepositoryMaking
    let chatRepositoryFactory: ChatRepositoryMaking
    let messageRepositoryFactory: ChatMessageRepositoryMaking
    let removedChatRepositoryFactory: RemovedChatRepositoryMaking
    let lastSyncOfferIdRepositoryFactory: LastSyncOfferIdRepositoryMaking
    let outgoingUpdateTimeRepositoryFactory: OutgoingUpdateTimeRepositoryMaking

    init(
        checkpointRepositoryFactory: DeviceSyncCheckpointRepositoryMaking = DeviceSyncCheckpointRepositoryFactory(),
        contactRepositoryFactory: ChatContactRepositoryMaking = ChatContactRepositoryFactory(),
        chatRepositoryFactory: ChatRepositoryMaking = ChatRepositoryFactory(),
        messageRepositoryFactory: ChatMessageRepositoryMaking = ChatMessageRepositoryFactory(),
        removedChatRepositoryFactory: RemovedChatRepositoryMaking = RemovedChatRepositoryFactory(),
        lastSyncOfferIdRepositoryFactory: LastSyncOfferIdRepositoryMaking = LastSyncOfferIdRepositoryFactory(),
        outgoingUpdateTimeRepositoryFactory: OutgoingUpdateTimeRepositoryMaking =
            OutgoingUpdateTimeRepositoryFactory()
    ) {
        self.checkpointRepositoryFactory = checkpointRepositoryFactory
        self.contactRepositoryFactory = contactRepositoryFactory
        self.chatRepositoryFactory = chatRepositoryFactory
        self.messageRepositoryFactory = messageRepositoryFactory
        self.removedChatRepositoryFactory = removedChatRepositoryFactory
        self.lastSyncOfferIdRepositoryFactory = lastSyncOfferIdRepositoryFactory
        self.outgoingUpdateTimeRepositoryFactory = outgoingUpdateTimeRepositoryFactory
    }
}
