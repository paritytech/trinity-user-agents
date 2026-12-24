import Foundation
import CoreData
import SubstrateSdk

extension ChatMessageEntityMapper {
    func updateChatBasedOnNewMessage(
        chatEntity: CDChat,
        message: Chat.LocalMessage,
        messageState: MessageState,
        messageEntity: CDChatMessage,
        context: NSManagedObjectContext
    ) throws {
        updateLastMessage(
            message: message,
            messageState: messageState,
            messageEntity: messageEntity,
            chatEntity: chatEntity
        )

        try updateMessageStatus(
            messageEntity: messageEntity,
            message: message,
            context: context
        )

        // Last: the rule reads the saved row back, including its status.
        try updateContactState(
            message: message,
            messageState: messageState,
            chatEntity: chatEntity,
            context: context
        )
    }
}

private extension ChatMessageEntityMapper {
    func updateLastMessage(
        message: Chat.LocalMessage,
        messageState: MessageState,
        messageEntity: CDChatMessage,
        chatEntity: CDChat
    ) {
        // system messages, reactions and edits shouldn't update lastDisplayMessage
        guard messageState.isNew, !message.isExcludedFromChatList else {
            return
        }

        guard let lastMessage = chatEntity.lastDisplayMessage else {
            chatEntity.lastDisplayMessage = messageEntity
            return
        }

        guard lastMessage.messageId != message.messageId else {
            return
        }

        let lastOrder = UInt64(bitPattern: lastMessage.order)
        let lastTimestamp = UInt64(bitPattern: lastMessage.timestamp)
        let newOrder = UInt64(bitPattern: messageEntity.order)
        let newTimestamp = UInt64(bitPattern: messageEntity.timestamp)

        guard (lastOrder, lastTimestamp) <= (newOrder, newTimestamp) else {
            return
        }

        lastMessage.lastDisplayMessageChat = nil
        chatEntity.lastDisplayMessage = messageEntity
    }

    /// Stored rows decide, so every source (inbox, extension, sync, transfer) and every arrival order reach the same
    /// values; both fields hold message times, so `isPeerLeft` compares the last departure with the last acceptance.
    func updateContactState(
        message: Chat.LocalMessage,
        messageState: MessageState,
        chatEntity: CDChat,
        context: NSManagedObjectContext
    ) throws {
        guard messageState.isNew, message.affectsContactState, let contact = chatEntity.contact else {
            return
        }

        let request: NSFetchRequest<CDChatMessage> = CDChatMessage.fetchRequest()
        request.predicate = NSCompoundPredicate(andPredicateWithSubpredicates: [
            .messages(in: chatEntity),
            NSPredicate(format: "%K IN %@", #keyPath(CDChatMessage.contentType), Self.contactStateContentTypes)
        ])

        let latest = try context.fetch(request).reduce(into: ContactStateTimes()) { times, row in
            times.record(row)
        }

        if let leftAt = latest.departure.map(Date.fromChatTimestamp), contact.peerLeftAt != leftAt {
            contact.peerLeftAt = leftAt
            // Synced rows are never sent back; a local departure is.
            if message.creationSource == .localDevice {
                contact.modifiedAt = Date()
            }
        }

        if let acceptedAt = latest.acceptance.map(Date.fromChatTimestamp), contact.acceptedAt != acceptedAt {
            contact.acceptedAt = acceptedAt
        }
    }

    func updateMessageStatus(
        messageEntity: CDChatMessage,
        message: Chat.LocalMessage,
        context: NSManagedObjectContext
    ) throws {
        let update = Chat.ChatMessageStatusUpdate(messageId: message.messageId, status: message.status)
        let updateMapper = ChatMessageStatusUpdateMapper()
        try updateMapper.populate(entity: messageEntity, from: update, using: context)
    }
}

private extension ChatMessageEntityMapper {
    static let contactStateContentTypes = [
        Chat.LocalMessage.Content.ContentType.leftChat,
        .chatAccepted,
        .multiChatAccepted
    ].map { Int16($0.rawValue) }
}

private extension Chat.LocalMessage {
    var affectsContactState: Bool {
        switch content {
        case .leftChat: status.isIncoming
        case .chatAccepted,
             .multiChatAccepted: true
        default: false
        }
    }
}

/// The newest departure and the newest acceptance among a chat's rows.
private struct ContactStateTimes {
    var departure: UInt64?
    var acceptance: UInt64?

    mutating func record(_ row: CDChatMessage) {
        let timestamp = UInt64(bitPattern: row.timestamp)

        switch UInt8(exactly: row.contentType).flatMap(Chat.LocalMessage.Content.ContentType.init(rawValue:)) {
        case .leftChat:
            // Our own leftChat says nothing about the peer.
            guard Chat.LocalMessage.Status(rawValue: row.status)?.isIncoming == true else { return }
            departure = max(departure ?? 0, timestamp)
        case .chatAccepted,
             .multiChatAccepted:
            acceptance = max(acceptance ?? 0, timestamp)
        default:
            return
        }
    }
}
