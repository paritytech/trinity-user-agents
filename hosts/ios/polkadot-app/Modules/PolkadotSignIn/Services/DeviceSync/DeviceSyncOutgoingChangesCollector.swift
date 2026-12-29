import CoreData
import Foundation
import MessageExchangeKit
import Operation_iOS

struct DeviceSyncCollectedChanges {
    var entities: [Chat.DeviceSyncEntity]
    var timePoint: UInt64
}

struct DeviceSyncOutgoingChangesCollector {
    private let pairedHosts: (any PairedHostsProviding)?
    private let contactRepositoryFactory: ChatContactRepositoryMaking
    private let messageRepositoryFactory: ChatMessageRepositoryMaking
    private let removedChatRepositoryFactory: RemovedChatRepositoryMaking
    private let chatStateCollector: DeviceSyncChatStateCollecting
    private let coinageStateCollector: DeviceSyncCoinageStateCollecting
    private let ownSignKeyIds: Set<String>

    /// - Parameter pairedHosts: `nil` for a transfer to a new phone, which pairs its own hosts.
    init(
        pairedHosts: (any PairedHostsProviding)?,
        contactRepositoryFactory: ChatContactRepositoryMaking,
        messageRepositoryFactory: ChatMessageRepositoryMaking,
        removedChatRepositoryFactory: RemovedChatRepositoryMaking,
        chatStateCollector: DeviceSyncChatStateCollecting,
        coinageStateCollector: DeviceSyncCoinageStateCollecting,
        ownSignKeyIds: Set<String>
    ) {
        self.pairedHosts = pairedHosts
        self.contactRepositoryFactory = contactRepositoryFactory
        self.messageRepositoryFactory = messageRepositoryFactory
        self.removedChatRepositoryFactory = removedChatRepositoryFactory
        self.chatStateCollector = chatStateCollector
        self.coinageStateCollector = coinageStateCollector
        self.ownSignKeyIds = ownSignKeyIds
    }

    func collectEntities(
        since checkpoint: UInt64?
    ) async throws -> DeviceSyncCollectedChanges {
        let timePoint = Date().toChatTimestamp()
        let cutoff = checkpoint.map { Date.fromChatTimestamp($0) }
        var entities: [Chat.DeviceSyncEntity] = []

        let deviceChanges = try await collectDeviceChanges(after: cutoff)
        let contactChanges = try await collectContactChanges(after: cutoff)
        let removedChatChanges = try await collectRemovedChatChanges(after: cutoff)
        let chatStateChanges = try await chatStateCollector.collect(after: cutoff)
        let messageChanges = try await collectMessageChanges(since: checkpoint)
        let seenStateChanges = try await chatStateCollector.collectSeenStates(after: cutoff)
        let coinageStateChanges = try await coinageStateCollector.collect(after: cutoff)

        entities.append(contentsOf: deviceChanges)
        entities.append(contentsOf: contactChanges)
        entities.append(contentsOf: removedChatChanges)
        entities.append(contentsOf: chatStateChanges)
        entities.append(contentsOf: messageChanges)
        entities.append(contentsOf: seenStateChanges)
        entities.append(contentsOf: coinageStateChanges)

        return DeviceSyncCollectedChanges(
            entities: entities,
            timePoint: timePoint
        )
    }
}

/// Position in the transfer order `(modifiedAt, timestamp, messageId)`: modification time, so a page's last row is
/// also the point to resume from; `timestamp` orders legacy rows whose `modifiedAt` is 0.
struct DeviceTransferMessageCursor: Equatable {
    let modifiedAt: UInt64
    let timestamp: UInt64
    let messageId: String
}

struct DeviceTransferMessagePage {
    var messages: [Chat.DeviceSyncWireMessage]
    var nextCursor: DeviceTransferMessageCursor?
    /// `modifiedAt` of the page's last row; 0 inside the legacy prefix.
    var lastModifiedAt: UInt64?
}

protocol DeviceTransferChangesCollecting {
    func collectChatStateEntities(since checkpoint: UInt64?) async throws -> [Chat.DeviceSyncEntity]
    func collectTrailingStateEntities(since checkpoint: UInt64?) async throws -> [Chat.DeviceSyncEntity]
    func countChatStateItems(since checkpoint: UInt64?) async throws -> Int
    func countTrailingStateItems(since checkpoint: UInt64?) async throws -> Int

    /// `modifiedUpTo` is compared with `modifiedAt`, or with `timestamp` for legacy rows that have none.
    func collectMessagePage(
        since checkpoint: UInt64?,
        modifiedUpTo bound: UInt64?,
        after cursor: DeviceTransferMessageCursor?,
        limit: Int
    ) async throws -> DeviceTransferMessagePage

    func countMessages(since checkpoint: UInt64?, modifiedUpTo bound: UInt64?) async throws -> Int
}

extension DeviceSyncOutgoingChangesCollector: DeviceTransferChangesCollecting {
    func collectChatStateEntities(since checkpoint: UInt64?) async throws -> [Chat.DeviceSyncEntity] {
        let cutoff = checkpoint.map { Date.fromChatTimestamp($0) }

        return try await collectContactChanges(after: cutoff)
            + collectRemovedChatChanges(after: cutoff)
            + chatStateCollector.collect(after: cutoff)
    }

    func collectTrailingStateEntities(since checkpoint: UInt64?) async throws -> [Chat.DeviceSyncEntity] {
        let cutoff = checkpoint.map { Date.fromChatTimestamp($0) }

        return try await chatStateCollector.collectSeenStates(after: cutoff) + coinageStateCollector
            .collect(after: cutoff)
    }

    func countChatStateItems(since checkpoint: UInt64?) async throws -> Int {
        let cutoff = checkpoint.map { Date.fromChatTimestamp($0) }

        let contacts = try await contactRepositoryFactory
            .createRepository(forFilter: contactsPredicate(after: cutoff))
            .fetchCountOperation()
            .asyncExecute()
        let removedChats = try await removedChatRepositoryFactory
            .createRepository(forFilter: cutoff.map { NSPredicate.removedChatsAtOrAfter($0) })
            .fetchCountOperation()
            .asyncExecute()

        return try await contacts + removedChats + chatStateCollector.count(after: cutoff)
    }

    func countTrailingStateItems(since checkpoint: UInt64?) async throws -> Int {
        let cutoff = checkpoint.map { Date.fromChatTimestamp($0) }

        return try await chatStateCollector.countSeenStates(after: cutoff) + coinageStateCollector.count(after: cutoff)
    }

    func collectMessagePage(
        since checkpoint: UInt64?,
        modifiedUpTo bound: UInt64?,
        after cursor: DeviceTransferMessageCursor?,
        limit: Int
    ) async throws -> DeviceTransferMessagePage {
        let filter = transferMessagesPredicate(since: checkpoint, modifiedUpTo: bound)

        // Read rows directly: the message model carries no `modifiedAt`, which is the page's resume point.
        return try await messageRepositoryFactory.databaseService.performRead { context in
            let request: NSFetchRequest<CDChatMessage> = CDChatMessage.fetchRequest()
            request.predicate = NSCompoundPredicate(andPredicateWithSubpredicates: [
                filter,
                cursor.map { NSPredicate.messagesInTransferOrder(after: $0) }
            ].compactMap { $0 })
            request.sortDescriptors = NSSortDescriptor.messagesInTransferOrder
            request.fetchLimit = limit

            let mapper = ChatMessageEntityMapper()
            let entities = try context.fetch(request)
            let messages = try entities.map { try mapper.transform(entity: $0) }
            let lastModifiedAt = entities.last.map { UInt64(bitPattern: $0.modifiedAt) }

            return DeviceTransferMessagePage(
                messages: messages.compactMap { Chat.DeviceSyncWireMessage(from: $0) },
                nextCursor: entities.count < limit ? nil : messages.last.map {
                    DeviceTransferMessageCursor(modifiedAt: lastModifiedAt ?? 0, message: $0)
                },
                lastModifiedAt: lastModifiedAt
            )
        }
    }

    func countMessages(since checkpoint: UInt64?, modifiedUpTo bound: UInt64?) async throws -> Int {
        try await messageRepositoryFactory
            .createRepository(forFilter: transferMessagesPredicate(since: checkpoint, modifiedUpTo: bound))
            .fetchCountOperation()
            .asyncExecute()
    }
}

private extension DeviceSyncOutgoingChangesCollector {
    func collectDeviceChanges(after cutoff: Date?) async throws -> [Chat.DeviceSyncEntity] {
        guard let pairedHosts else {
            return []
        }
        // `pairedAt` has whole seconds: a host paired in the cutoff's own second is sent again rather than lost.
        let cutoffSeconds = cutoff.map { UInt64($0.timeIntervalSince1970) } ?? 0
        let wireDevices = try await pairedHosts.hosts()
            .filter { $0.pairedAt >= cutoffSeconds }
            .map { Chat.DeviceSyncWireDevice(from: $0) }
        return wireDevices.isEmpty ? [] : [.devices(wireDevices)]
    }

    func collectContactChanges(after cutoff: Date?) async throws -> [Chat.DeviceSyncEntity] {
        let contacts = try await contactRepositoryFactory
            .createRepository(forFilter: contactsPredicate(after: cutoff))
            .fetchAllOperation(with: .init())
            .asyncExecute()

        let chatIds = contacts.map { Chat.DeviceSyncChatId.contact(accountId: $0.accountId) }

        return chatIds.isEmpty ? [] : [.chatsAdded(chatIds)]
    }

    func contactsPredicate(after cutoff: Date?) -> NSPredicate {
        let predicates: [NSPredicate] = [
            cutoff.map { NSPredicate.contactsAcceptedAtOrAfter($0) },
            NSPredicate.acceptedContacts,
            NSPredicate(format: "%K IN %@", #keyPath(CDChatContact.ownSignKeyId), Array(ownSignKeyIds))
        ].compactMap { $0 }

        return NSCompoundPredicate(andPredicateWithSubpredicates: predicates)
    }

    func collectRemovedChatChanges(after cutoff: Date?) async throws -> [Chat.DeviceSyncEntity] {
        let removedFilter = cutoff.map { NSPredicate.removedChatsAtOrAfter($0) }
        let removedChats = try await removedChatRepositoryFactory
            .createRepository(forFilter: removedFilter)
            .fetchAllOperation(with: .init())
            .asyncExecute()

        let chatIds = removedChats.map { Chat.DeviceSyncChatId.contact(accountId: $0.accountId) }
        return chatIds.isEmpty ? [] : [.chatsRemoved(chatIds)]
    }

    func collectMessageChanges(since checkpoint: UInt64?) async throws -> [Chat.DeviceSyncEntity] {
        let multideviceSignKeyIds = ownSignKeyIds
        guard !multideviceSignKeyIds.isEmpty else { return [] }

        let messageFilter = NSPredicate.syncableMessagesForAcceptedContacts(
            since: checkpoint,
            ownSignKeyIds: multideviceSignKeyIds
        )
        let messages = try await messageRepositoryFactory
            .createRepository(forFilter: messageFilter, sortDescriptors: NSSortDescriptor.messagesInSyncOrder)
            .fetchAllOperation(with: .init())
            .asyncExecute()

        let wireMessages = messages.compactMap { Chat.DeviceSyncWireMessage(from: $0) }
        return wireMessages.isEmpty ? [] : [.messages(wireMessages)]
    }

    func transferMessagesPredicate(since checkpoint: UInt64?, modifiedUpTo bound: UInt64?) -> NSPredicate {
        let predicates = [
            NSPredicate.syncableMessagesForAcceptedContacts(since: checkpoint, ownSignKeyIds: ownSignKeyIds),
            bound.map { NSCompoundPredicate(notPredicateWithSubpredicate: NSPredicate.messagesModifiedAfter($0)) }
        ].compactMap { $0 }

        return NSCompoundPredicate(andPredicateWithSubpredicates: predicates)
    }
}

private extension DeviceTransferMessageCursor {
    init(modifiedAt: UInt64, message: Chat.LocalMessage) {
        self.init(modifiedAt: modifiedAt, timestamp: message.timestamp, messageId: message.messageId)
    }
}

private extension NSPredicate {
    static func messagesInTransferOrder(after cursor: DeviceTransferMessageCursor) -> NSPredicate {
        let modifiedAt = #keyPath(CDChatMessage.modifiedAt)
        let timestamp = #keyPath(CDChatMessage.timestamp)
        let rawModifiedAt = Int64(bitPattern: cursor.modifiedAt)
        let rawTimestamp = Int64(bitPattern: cursor.timestamp)

        return NSCompoundPredicate(orPredicateWithSubpredicates: [
            NSPredicate(format: "%K > %lld", modifiedAt, rawModifiedAt),
            NSPredicate(format: "%K == %lld AND %K > %lld", modifiedAt, rawModifiedAt, timestamp, rawTimestamp),
            NSPredicate(
                format: "%K == %lld AND %K == %lld AND %K > %@",
                modifiedAt,
                rawModifiedAt,
                timestamp,
                rawTimestamp,
                #keyPath(CDChatMessage.messageId),
                cursor.messageId
            )
        ])
    }
}

private extension NSSortDescriptor {
    static var messagesInSyncOrder: [NSSortDescriptor] {
        [
            NSSortDescriptor(key: #keyPath(CDChatMessage.order), ascending: true),
            NSSortDescriptor(key: #keyPath(CDChatMessage.timestamp), ascending: true),
            NSSortDescriptor(key: #keyPath(CDChatMessage.messageId), ascending: true)
        ]
    }

    static var messagesInTransferOrder: [NSSortDescriptor] {
        [
            NSSortDescriptor(key: #keyPath(CDChatMessage.modifiedAt), ascending: true),
            NSSortDescriptor(key: #keyPath(CDChatMessage.timestamp), ascending: true),
            NSSortDescriptor(key: #keyPath(CDChatMessage.messageId), ascending: true)
        ]
    }
}
