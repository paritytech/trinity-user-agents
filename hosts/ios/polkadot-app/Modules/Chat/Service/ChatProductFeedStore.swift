import CoreData
import Foundation
import Operation_iOS
import StructuredConcurrency
import TrUAPIHost

protocol ChatProductFeedStoring: Sendable {
    /// The room and the messages that `read` names, read from one state of the store, between two writes, in a
    /// transaction that ends before this returns. Throws only for a failure of the store.
    func read(_ read: ChatFeedRead, productId: ChatExtension.Id, roomId: String) async throws -> ChatFeedSnapshot

    /// Makes the write of `apply` if the room still reads as its `expected` snapshot, in one transaction with that
    /// read. Otherwise writes nothing and answers the room as it reads now. Throws only for a failure of the store,
    /// which rolls the transaction back.
    func applyIfCurrent(
        _ apply: ChatFeedApply,
        productId: ChatExtension.Id,
        roomId: String
    ) async throws -> ChatFeedApplyOutcome
}

/// The store of the feed updates of a product in the chat store.
///
/// The core decides each update: it reads a snapshot with `read`, and asks for the write with `applyIfCurrent`,
/// which reads the room again in its write transaction and writes only if the room still reads as the core read it.
/// This store decides nothing. The rows go through `ChatMessageEntityMapper`, so the order, the last message of the
/// chat and the unread marks stay correct.
final class ChatProductFeedStore: ChatProductFeedStoring, @unchecked Sendable {
    private let databaseService: CoreDataServiceProtocol
    private let mapper: ChatMessageEntityMapper

    init(
        databaseService: CoreDataServiceProtocol,
        orderAllocator: ChatMessageOrderAllocating = FileChatMessageOrderAllocator.shared
    ) {
        self.databaseService = databaseService
        mapper = ChatMessageEntityMapper(orderAllocator: orderAllocator)
    }

    func read(_ read: ChatFeedRead, productId: ChatExtension.Id, roomId: String) async throws -> ChatFeedSnapshot {
        let chatId = Chat.Id.chatExtension(productId, roomId: roomId)
        let productOrigin = Chat.LocalMessage.Origin.chatExtension(productId)

        // On the writer, between two writes: a reader of the app's store fetches the room and each message at
        // whatever the store holds then, so a write that commits between those fetches would mix two states of the
        // room in one snapshot. The block changes nothing, so the writer saves nothing and announces nothing.
        return try await databaseService.performWrite { context in
            let chat: CDChat? = try context.first(for: .chat(for: chatId.rawRepresentation))
            return try FeedReader(chat: chat, chatId: chatId, productOrigin: productOrigin, context: context)
                .snapshot(of: read)
        }
    }

    func applyIfCurrent(
        _ apply: ChatFeedApply,
        productId: ChatExtension.Id,
        roomId: String
    ) async throws -> ChatFeedApplyOutcome {
        let chatId = Chat.Id.chatExtension(productId, roomId: roomId)
        let productOrigin = Chat.LocalMessage.Origin.chatExtension(productId)

        return try await databaseService.performWrite { [mapper] context in
            let chat: CDChat? = try context.first(for: .chat(for: chatId.rawRepresentation))
            let reader = FeedReader(chat: chat, chatId: chatId, productOrigin: productOrigin, context: context)
            let current = try reader.snapshot(of: apply.read)
            guard current == apply.expected else {
                return .changed(current: current)
            }

            guard let chat else {
                throw ChatProductFeedStoreError.writeWithoutRoom
            }

            let writer = FeedWriter(
                chat: chat,
                chatId: chatId,
                productOrigin: productOrigin,
                reader: reader,
                mapper: mapper,
                context: context
            )
            try writer.apply(apply.write, of: apply.update)
            return .committed
        }
    }
}

enum ChatProductFeedStoreError: Error {
    /// The core asked for a write in a room that the store does not hold.
    case writeWithoutRoom
    /// The core named a message that the room does not hold.
    case unexpectedTarget
    /// The core asked for a write that the update does not carry, for example an insert for an edit.
    case writeDoesNotMatchUpdate
}

/// A message that the store found at one id, in the room of the update.
private struct FoundMessage {
    let stored: ChatStoredMessage
    let entity: CDChatMessage
}

/// The reads of one feed update, in the transaction that reads or writes it.
private struct FeedReader {
    let chat: CDChat?
    let chatId: Chat.Id
    let productOrigin: Chat.LocalMessage.Origin
    let context: NSManagedObjectContext

    /// The room, its configuration and the messages at the ids of `read`, pushed and bare apart.
    func snapshot(of read: ChatFeedRead) throws -> ChatFeedSnapshot {
        guard let chat else {
            return ChatFeedSnapshot(room: nil)
        }

        let chatKey = Chat.ProductMessageId.chatKey(of: chatId)
        let config = Chat.RoomDeclarations(entity: chat.roomMetadata).config.flatMap { decodeChatRoomConfig(bytes: $0) }
        let matches = { (messageId: String) throws -> ChatFeedMatches in
            try ChatFeedMatches(
                pushed: message(at: chatStoredMessageId(chatKey: chatKey, messageId: messageId))?.stored,
                bare: message(at: messageId)?.stored
            )
        }

        return try ChatFeedSnapshot(room: ChatFeedRoomSnapshot(
            chatKey: chatKey,
            persist: config?.productSource != true,
            target: matches(read.messageId),
            replyTo: read.replyTo.map(matches) ?? ChatFeedMatches(pushed: nil, bare: nil)
        ))
    }

    /// The message the room holds at `storedId`. An edit row is not a message, so no id names one.
    func message(at storedId: String) throws -> FoundMessage? {
        guard let chat else {
            return nil
        }

        let request: NSFetchRequest<CDChatMessage> = CDChatMessage.fetchRequest()
        request.predicate = NSCompoundPredicate(andPredicateWithSubpredicates: [
            .messages(in: chat),
            .messages(withIds: [storedId]),
            NSCompoundPredicate(notPredicateWithSubpredicate: .messageByContentType(.edited))
        ])

        guard let entity = try context.fetch(request).first, let messageId = entity.messageId else {
            return nil
        }

        return FoundMessage(stored: ChatStoredMessage(storedId: messageId, author: author(of: entity)), entity: entity)
    }

    private func author(of entity: CDChatMessage) -> ChatMessageAuthor {
        let origin = Chat.LocalMessage.Origin(rawType: entity.originType, rawKey: entity.originKey)

        if origin == .user {
            return .user
        }

        return origin == productOrigin ? .product : .other
    }
}

/// The write that the core decided for one feed update, inside the same transaction.
private struct FeedWriter {
    let chat: CDChat
    let chatId: Chat.Id
    /// The origin of every message and reaction that a participant of the product writes.
    let productOrigin: Chat.LocalMessage.Origin
    /// Finds the message that the write names, in the same transaction.
    let reader: FeedReader
    let mapper: ChatMessageEntityMapper
    let context: NSManagedObjectContext

    func apply(_ write: ChatFeedWrite, of update: ChatFeedUpdate) throws {
        switch write {
        case let .insert(storedId, replyTo):
            try insert(update, storedId: storedId, replyTo: replyTo)
        case let .edit(storedId, editedAt):
            try edit(storedId, body: update.editedBody, editedAt: editedAt)
        case let .replace(storedId, replyTo):
            try replace(storedId, message: update.pushedMessage, replyTo: replyTo)
        case let .placeReaction(storedId, participantId, emoji):
            try placeReaction(on: storedId, participantId: participantId, emoji: emoji)
        case let .removeReaction(storedId, participantId, emoji):
            try removeReaction(from: storedId, participantId: participantId, emoji: emoji)
        case let .setStatus(storedId, status):
            try setStatus(of: storedId, to: status)
        case let .delete(storedId):
            try delete(storedId)
        case .nothing,
             .showOnly:
            break
        }
    }
}

private extension FeedWriter {
    func insert(_ update: ChatFeedUpdate, storedId: String, replyTo: String?) throws {
        guard case let .new(message) = update else {
            throw ChatProductFeedStoreError.writeDoesNotMatchUpdate
        }

        let local = Chat.LocalMessage(
            messageId: storedId,
            chatId: chatId,
            origin: productOrigin,
            creationSource: .localDevice,
            status: .incoming(.new),
            timestamp: message.timestamp,
            content: message.body.nativeContent(replyTo: replyTo),
            reactions: [],
            compactionId: nil,
            relatedMessages: []
        )

        let entity = try context.insertNew(CDChatMessage.self)
        try mapper.populate(entity: entity, from: local, using: context)
    }

    /// Draws a message again in place, for example a call that ended. The message shows no "edited".
    func replace(_ storedId: String, message: ChatMessage?, replyTo: String?) throws {
        guard let message else {
            throw ChatProductFeedStoreError.writeDoesNotMatchUpdate
        }

        let entity = try requireTarget(storedId)
        let current = try mapper.transform(entity: entity)
        let newContent = message.body.nativeContent(replyTo: replyTo)
        try mapper.populate(entity: entity, from: current.replacingContent(newContent), using: context)
    }

    /// Replaces the content in place, so every body kind can change and the chat list shows the new text. The
    /// message keeps what it replies to. A text body also gets one edit row, so the bubble shows "edited".
    func edit(_ storedId: String, body: ChatMessageBody?, editedAt: UInt64) throws {
        guard let body else {
            throw ChatProductFeedStoreError.writeDoesNotMatchUpdate
        }

        let entity = try requireTarget(storedId)
        let current = try mapper.transform(entity: entity)

        let replyTo: String? = if case let .reply(reply) = current.content { reply.messageId } else { nil }
        let newContent = body.nativeContent(replyTo: replyTo)

        try mapper.populate(entity: entity, from: current.replacingContent(newContent), using: context)

        if let text = newContent.editableText {
            try saveEditRow(for: current.messageId, text: text, editedAt: editedAt)
        }
    }

    /// Removes a message of the product with its edit row, its reactions and its unread mark. When the chat list
    /// shows the message, it shows the newest message that is left.
    func delete(_ storedId: String) throws {
        let entity = try requireTarget(storedId)

        let removed = [entity] + ((entity.relatedMessages as? Set<CDChatMessage>) ?? [])
        let removedIds = Set(removed.compactMap(\.messageId))

        let unreadMarks = (chat.unreadMessages as? Set<CDChatUnreadMessage>) ?? []
        for unread in unreadMarks where removedIds.contains(unread.messageId ?? "") {
            context.delete(unread)
        }

        if chat.lastDisplayMessage == entity {
            chat.lastDisplayMessage = try newestListedMessage(excluding: removedIds)
        }

        removed.forEach(context.delete)
    }

    /// One edit row for each message, which each edit replaces. A product that streams an answer edits a
    /// message many times, and the store keeps the newest edit only. The row has an id of its own kind, and the
    /// store refuses to write over a row that is not the edit row of this message.
    func saveEditRow(for storedId: Chat.MessageId, text: String, editedAt: UInt64) throws {
        let edit = Chat.LocalMessage(
            messageId: Chat.ProductMessageId.editRecord(of: storedId),
            chatId: chatId,
            origin: productOrigin,
            creationSource: .localDevice,
            status: .incoming(.seen),
            timestamp: editedAt,
            content: .edited(.init(messageId: storedId, newContent: .init(text: text, attachments: nil))),
            reactions: [],
            compactionId: nil,
            relatedMessages: []
        )

        let existing: CDChatMessage? = try context.first(for: .chatMessage(with: edit.messageId))
        if let existing, try !isEditRow(existing, of: storedId) {
            throw ChatProductFeedStoreError.unexpectedTarget
        }

        let entity = try existing ?? context.insertNew(CDChatMessage.self)
        try mapper.populate(entity: entity, from: edit, using: context)
    }

    /// Whether a row is the edit row of the message with this stored id, in this room.
    func isEditRow(_ entity: CDChatMessage, of storedId: Chat.MessageId) throws -> Bool {
        guard
            entity.chat == chat,
            case let .edited(edit) = try mapper.transform(entity: entity).content else {
            return false
        }

        return edit.messageId == storedId
    }

    func placeReaction(on storedId: String, participantId: String, emoji: String) throws {
        let entity = try requireTarget(storedId)
        let identifier = reactionIdentifier(storedId, participantId: participantId, emoji: emoji)

        let reaction: CDChatMessageReaction = try context.first(for: .reaction(identifier: identifier))
            ?? context.insertNew(CDChatMessageReaction.self)
        reaction.identifier = identifier
        reaction.emoji = emoji
        reaction.originType = productOrigin.rawType
        reaction.originKey = productOrigin.rawKey
        reaction.timestamp = Int64(bitPattern: Date().toChatTimestamp())
        reaction.message = entity
    }

    func removeReaction(from storedId: String, participantId: String, emoji: String) throws {
        _ = try requireTarget(storedId)
        let identifier = reactionIdentifier(storedId, participantId: participantId, emoji: emoji)

        if let reaction: CDChatMessageReaction = try context.first(for: .reaction(identifier: identifier)) {
            context.delete(reaction)
        }
    }

    /// The core gives a status only for a message of the user. The native chat draws it with its own ticks.
    func setStatus(of storedId: String, to status: ChatMessageStatus) throws {
        let entity = try requireTarget(storedId)

        try ChatMessageStatusUpdateMapper().populate(
            entity: entity,
            from: Chat.ChatMessageStatusUpdate(messageId: storedId, status: .outgoing(status.outgoingStatus)),
            using: context
        )
    }
}

private extension FeedWriter {
    func requireTarget(_ storedId: String) throws -> CDChatMessage {
        guard let target = try reader.message(at: storedId)?.entity else {
            throw ChatProductFeedStoreError.unexpectedTarget
        }

        return target
    }

    /// The newest message of the room that the chat list can show.
    func newestListedMessage(excluding excludedIds: Set<String>) throws -> CDChatMessage? {
        let request: NSFetchRequest<CDChatMessage> = CDChatMessage.fetchRequest()
        request.predicate = .messages(in: chat)
        request.sortDescriptors = [
            NSSortDescriptor(key: #keyPath(CDChatMessage.order), ascending: false),
            NSSortDescriptor(key: #keyPath(CDChatMessage.timestamp), ascending: false)
        ]

        return try context.fetch(request).first { message in
            let contentType = Chat.LocalMessage.Content.ContentType(rawValue: UInt8(clamping: message.contentType))
            return !excludedIds.contains(message.messageId ?? "") && contentType?.isExcludedFromChatList == false
        }
    }

    /// A reaction row for each participant and emoji. The reaction of the product itself has the identifier
    /// of a reaction of the first version.
    func reactionIdentifier(_ storedId: String, participantId: String, emoji: String) -> String {
        let base = "\(storedId)_\(emoji)_\(productOrigin.rawType)"
        return participantId == Chat.ProductParticipant.product ? base : base + "_" + participantId
    }
}

private extension ChatFeedUpdate {
    /// The message of `New` and `Replaced`.
    var pushedMessage: ChatMessage? {
        switch self {
        case let .new(message),
             let .replaced(message): message
        default: nil
        }
    }

    var editedBody: ChatMessageBody? {
        if case let .edited(_, body, _) = self { body } else { nil }
    }
}

private extension NSPredicate {
    static func reaction(identifier: String) -> NSPredicate {
        NSPredicate(format: "%K == %@", #keyPath(CDChatMessageReaction.identifier), identifier)
    }
}

private extension Chat.LocalMessage.Content {
    /// The text that an edit row carries, for the bodies whose bubble reads the newest edit.
    var editableText: String? {
        switch self {
        case let .text(text): text
        case let .reply(reply): reply.ownContent.text
        default: nil
        }
    }
}
