import CoreData
import Foundation

extension NSManagedObjectContext {
    /// The chat's seen marks as the newest qualifying message at or below each stored order; nil when neither resolves.
    func seenState(of chat: CDChat) throws -> Chat.DeviceSyncChatSeenState? {
        guard let chatId = chat.chatId, case let .person(accountId) = chatId else { return nil }

        let peerSeen = chat.peerSeenOrder > 0
            ? try newestSeenMark(matching: .postedOutgoingMessages(in: chatId, orderAtOrBefore: chat.peerSeenOrder))
            : nil
        let sentSeen = chat.lastSentSeenOrder > 0
            ? try newestSeenMark(matching: .incomingMessages(in: chatId, orderAtOrBefore: chat.lastSentSeenOrder))
            : nil

        guard peerSeen != nil || sentSeen != nil else { return nil }

        return Chat.DeviceSyncChatSeenState(
            chatId: .contact(accountId: accountId),
            peerSeen: peerSeen,
            sentSeen: sentSeen
        )
    }
}

private extension NSManagedObjectContext {
    func newestSeenMark(matching predicate: NSPredicate) throws -> Chat.DeviceSyncSeenMark? {
        let request = CDChatMessage.fetchRequest()
        request.predicate = predicate
        request.sortDescriptors = [
            NSSortDescriptor(key: #keyPath(CDChatMessage.order), ascending: false),
            NSSortDescriptor(key: #keyPath(CDChatMessage.timestamp), ascending: false)
        ]
        request.fetchLimit = 1

        guard let message = try fetch(request).first, let messageId = message.messageId else { return nil }

        return Chat.DeviceSyncSeenMark(messageId: messageId, timestamp: UInt64(bitPattern: message.timestamp))
    }
}
