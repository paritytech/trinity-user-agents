import Foundation
import MessageExchangeKit
import Operation_iOS
import IssueMonitoring
import Products
import SubstrateSdk

/// An entity that could not be applied; the update carrying it is not acknowledged.
struct DeviceSyncApplyError: Error {
    let entity: Chat.DeviceSyncEntity
    let underlying: Error
}

enum DeviceSyncContactResolutionError: Error {
    case unresolved(AccountId)
}

final class DeviceSyncIncomingUpdateApplier {
    private let remoteContactResolver: RemoteContactResolving
    private let noContactStrategy: any DeviceSyncNoContactStrategyProtocol
    private let contactRepositoryFactory: ChatContactRepositoryMaking
    private let chatRepositoryFactory: ChatRepositoryMaking
    private let messageRepositoryFactory: ChatMessageRepositoryMaking
    private let removedChatRepositoryFactory: RemovedChatRepositoryMaking
    private let notificationsCleaner: PushNotificationsCleaning
    private let chatAcceptedApplier: DeviceSyncChatAcceptedApplier
    private let chatStateApplier: DeviceSyncChatStateApplying
    private let coinageStateApplier: DeviceSyncCoinageStateApplying
    private let nftApplier: DeviceTransferNftApplier?
    private let flow: any DevicePeerConnectionFlowing
    private let skippedEntityDiagnostic: IssueDiagnostic
    private let peerLogger: LoggerProtocol

    init(
        remoteContactResolver: RemoteContactResolving,
        noContactStrategy: any DeviceSyncNoContactStrategyProtocol,
        contactRepositoryFactory: ChatContactRepositoryMaking,
        chatRepositoryFactory: ChatRepositoryMaking,
        messageRepositoryFactory: ChatMessageRepositoryMaking,
        removedChatRepositoryFactory: RemovedChatRepositoryMaking,
        chatStateApplier: DeviceSyncChatStateApplying,
        coinageStateApplier: DeviceSyncCoinageStateApplying,
        nftApplier: DeviceTransferNftApplier? = nil,
        flow: any DevicePeerConnectionFlowing,
        contactsStorageService: ContactsLocalStorageServicing = ContactsLocalStorageService(),
        notificationsCleaner: PushNotificationsCleaning,
        storageFacade: StorageFacadeProtocol = UserDataStorageFacade.shared,
        skippedEntityDiagnostic: IssueDiagnostic = NoopIssueDiagnostic(),
        peerLogger: LoggerProtocol
    ) {
        self.remoteContactResolver = remoteContactResolver
        self.noContactStrategy = noContactStrategy
        self.contactRepositoryFactory = contactRepositoryFactory
        self.chatRepositoryFactory = chatRepositoryFactory
        self.messageRepositoryFactory = messageRepositoryFactory
        self.removedChatRepositoryFactory = removedChatRepositoryFactory
        self.chatStateApplier = chatStateApplier
        self.coinageStateApplier = coinageStateApplier
        self.nftApplier = nftApplier
        self.notificationsCleaner = notificationsCleaner
        self.flow = flow
        self.skippedEntityDiagnostic = skippedEntityDiagnostic
        chatAcceptedApplier = DeviceSyncChatAcceptedApplier(
            storageFacade: storageFacade,
            contactsStorageService: contactsStorageService,
            peerLogger: peerLogger
        )
        self.peerLogger = peerLogger
    }

    /// Returns the transfer states whose message hasn't arrived yet.
    /// Throws `DeviceSyncApplyError` on the first failed entity, before the ack, so the sender resends the update.
    @discardableResult
    func apply(_ update: Chat.DeviceSyncUpdate) async throws -> [Chat.DeviceSyncCoinageMessageStatusUpdate] {
        var waitingStates: [Chat.DeviceSyncCoinageMessageStatusUpdate] = []

        for entity in update.entities {
            waitingStates += try await applyEntity(
                entity,
                updateId: update.id,
                updateTimePoint: update.timePoint
            )
        }

        try Task.checkCancellation()
        let ack = Chat.DeviceSyncUpdateAck(id: update.id)
        try await flow.sendAck(ack)
        peerLogger.debug("Sent SyncUpdateAck id=\(ack.id)")

        return waitingStates
    }
}

private extension DeviceSyncIncomingUpdateApplier {
    // swiftlint:disable:next cyclomatic_complexity
    func applyEntity(
        _ entity: Chat.DeviceSyncEntity,
        updateId: UInt32,
        updateTimePoint: UInt64
    ) async throws -> [Chat.DeviceSyncCoinageMessageStatusUpdate] {
        do {
            switch entity {
            case let .devices(devices):
                peerLogger.debug("Applying \(devices.count) device(s) from sync (no-op, handled by SSO)")
            case let .chatsAdded(chatIds):
                peerLogger.debug("Applying \(chatIds.count) chatsAdded from sync")
                try await applyChatsAdded(chatIds, updateTimePoint: updateTimePoint)
            case let .chatsRemoved(chatIds):
                peerLogger.debug("Applying \(chatIds.count) chatsRemoved from sync")
                try await applyChatsRemoved(chatIds, remoteTimestamp: updateTimePoint)
            case let .messages(messages):
                peerLogger.debug("Applying \(messages.count) message(s) from sync")
                try await applyMessages(messages)
            case .chatsBlocked,
                 .incomingRequestsAdded,
                 .incomingRequestsStatusUpdated,
                 .outgoingRequestsAdded,
                 .outgoingRequestsStatusUpdated,
                 .contactDevicesChanged,
                 .chatsSeenStateUpdated:
                try await applyChatState(entity)
            case let .coinsHandedOff(coins):
                try await coinageStateApplier.applyHandedOffCoins(coins)
            case let .coinageMessagesStatusUpdated(updates):
                return try await coinageStateApplier.applyTransferStates(updates)
            case let .nftPurses(purses):
                await applyNftOrSkip(entity) { try await $0.applyPurses(purses) }
            case let .nftHandoffs(handoffs):
                await applyNftOrSkip(entity) { try await $0.applyHandoffs(handoffs) }
            case let .nftCheques(cheques):
                await applyNftOrSkip(entity) { try await $0.applyCheques(cheques) }
            }
        } catch {
            peerLogger.error(
                "Failed entity in sync update id=\(updateId) " +
                    "entity=\([entity].syncLogSummary): \(error)"
            )
            skippedEntityDiagnostic.recordFailure(
                for: entity.logLabel,
                error: error,
                counters: [entity.logLabel: entity.itemCount]
            )
            throw DeviceSyncApplyError(entity: entity, underlying: error)
        }

        return []
    }

    func applyChatState(_ entity: Chat.DeviceSyncEntity) async throws {
        switch entity {
        case let .chatsBlocked(states):
            try await chatStateApplier.applyBlockStates(states)
        case let .incomingRequestsAdded(requests):
            try await chatStateApplier.applyIncomingRequests(requests)
        case let .incomingRequestsStatusUpdated(updates):
            try await chatStateApplier.applyIncomingStatusUpdates(updates)
        case let .outgoingRequestsAdded(requests):
            try await chatStateApplier.applyOutgoingRequests(requests)
        case let .outgoingRequestsStatusUpdated(updates):
            try await chatStateApplier.applyOutgoingStatusUpdates(updates)
        case let .contactDevicesChanged(changes):
            try await chatStateApplier.applyContactDeviceChanges(changes)
        case let .chatsSeenStateUpdated(states):
            try await chatStateApplier.applySeenStates(states)
        default:
            break
        }
    }

    /// The core finds the NFTs themselves again, so a failure here must not hold back the chats and coins.
    func applyNftOrSkip(
        _ entity: Chat.DeviceSyncEntity,
        apply: (DeviceTransferNftApplier) async throws -> Void
    ) async {
        guard let nftApplier else {
            peerLogger.warning("Skipping \([entity].syncLogSummary): only a device transfer carries NFT data")
            return
        }

        do {
            try await apply(nftApplier)
        } catch {
            peerLogger.error("Skipping \([entity].syncLogSummary), the core didn't store it: \(error)")
            skippedEntityDiagnostic.recordFailure(
                for: "\(entity.logLabel)-not-stored",
                error: error,
                counters: [entity.logLabel: entity.itemCount]
            )
        }
    }

    func applyChatsAdded(
        _ chatIds: [Chat.DeviceSyncChatId],
        updateTimePoint: UInt64
    ) async throws {
        let contactRepository = contactRepositoryFactory.createRepository(forFilter: nil)
        let chatRepository = chatRepositoryFactory.createRepository(forFilter: nil)

        for chatId in chatIds {
            switch chatId {
            case let .contact(accountId):
                let hex = accountId.toHex()

                let existing = try await contactRepository
                    .fetchOperation(by: { hex }, options: .init())
                    .asyncExecute()

                guard existing == nil else {
                    peerLogger.debug("Contact \(hex) already exists, skipping")
                    continue
                }

                guard let remoteContact = try await remoteContactResolver.fetch(
                    by: accountId
                ) else {
                    try handleMissingContact(accountId)
                    continue
                }

                noContactStrategy.didResolve(accountId)

                var contact = try Chat.Contact(
                    remoteContact: remoteContact,
                    ownKeyId: .main()
                )
                contact.acceptedAt = Date.fromChatTimestamp(updateTimePoint)

                let saveContactOp = contactRepository.saveOperation({ [contact] }, { [] })
                try await saveContactOp.asyncExecute()

                let chat = Chat.LocalModel.newChatWithContact(contact)
                let saveChatOp = chatRepository.saveOperation({ [chat] }, { [] })
                try await saveChatOp.asyncExecute()

                peerLogger.debug("Resolved and saved synced contact \(hex) with chat")
            }
        }
    }

    func handleMissingContact(_ accountId: AccountId) throws {
        let hex = accountId.toHex()

        if noContactStrategy.shouldRetry(missing: accountId) {
            peerLogger.warning("No on-chain data for synced contact \(hex), failing the update to retry")
            throw DeviceSyncContactResolutionError.unresolved(accountId)
        }

        peerLogger.warning("No on-chain data for synced contact \(hex), skipping")
        skippedEntityDiagnostic.recordFailure(
            for: "chatsAdded-unresolvable",
            error: nil,
            counters: ["contacts": 1]
        )
    }

    func applyChatsRemoved(
        _ chatIds: [Chat.DeviceSyncChatId],
        remoteTimestamp: UInt64
    ) async throws {
        let identifiersToRemove = chatIds.map { chatId in
            switch chatId {
            case let .contact(accountId):
                accountId.toHex()
            }
        }

        guard !identifiersToRemove.isEmpty else { return }

        let contactRepository = contactRepositoryFactory.createRepository(forFilter: nil)
        let deleteOperation = contactRepository.saveOperation({ [] }, { identifiersToRemove })
        try await deleteOperation.asyncExecute()

        // Record tombstones so the removal is synced to other devices as well.
        // Use the remote peer's timestamp for correct dedup across devices.
        let removedChatRepository = removedChatRepositoryFactory.createRepository(forFilter: nil)
        let removedAt = Date.fromChatTimestamp(remoteTimestamp)
        let tombstones = chatIds.map { chatId -> Chat.RemovedChat in
            switch chatId {
            case let .contact(accountId):
                Chat.RemovedChat(accountId: accountId, removedAt: removedAt)
            }
        }
        let tombstoneOperation = removedChatRepository.saveOperation({ tombstones }, { [] })
        try await tombstoneOperation.asyncExecute()

        await notificationsCleaner.cleanNotifications(from: Set(tombstones.map(\.accountId)))

        peerLogger.debug("Removed \(identifiersToRemove.count) contact(s) from sync")
    }

    func applyMessages(_ wireMessages: [Chat.DeviceSyncWireMessage]) async throws {
        try await chatAcceptedApplier.apply(wireMessages)

        let localMessages = wireMessages.compactMap { $0.toLocal() }
        peerLogger.debug("Applying \(localMessages.count) from \(wireMessages.count) message(s) from sync")

        guard !localMessages.isEmpty else {
            peerLogger.debug("No local messages to apply after conversion")
            return
        }

        let messageRepository = messageRepositoryFactory.createRepository(forFilter: nil)
        let incomingMessageFilter = DeviceSyncIncomingMessageFilter(
            repository: messageRepository,
            peerLogger: peerLogger
        )
        let messagesToSave = try await incomingMessageFilter.filterMessagesToApply(
            in: localMessages
        )
        let applied = try await saveMessagesPerChat(messagesToSave, repository: messageRepository)

        peerLogger.debug("Applied \(applied) of \(localMessages.count) message(s) from sync")
    }

    // Saved per chat so a chat skipped as unresolvable costs only its own rows, not the page.
    func saveMessagesPerChat(
        _ messages: [Chat.LocalMessage],
        repository: AnyDataProviderRepository<Chat.LocalMessage>
    ) async throws -> Int {
        var applied = 0

        for (chatId, group) in Dictionary(grouping: messages, by: \.chatId) {
            do {
                try await repository.saveOperation({ group }, { [] }).asyncExecute()
                applied += group.count
            } catch ChatMessageEntityMapper.MapperError.missingChat {
                peerLogger.warning("Skipping \(group.count) message(s) for missing chat \(chatId)")
                skippedEntityDiagnostic.recordFailure(
                    for: "messages-missing-chat",
                    error: nil,
                    counters: ["messages": group.count]
                )
            }
        }

        return applied
    }
}
