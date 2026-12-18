import CoreData
import Foundation

/// Resolves seen marks to local message orders for live receipts and synced seen state alike: the exact message
/// first, else the newest candidate at or before the mark's timestamp.
extension NSManagedObjectContext {
    func seenReceiptOrder(
        for contents: [ChatRemoteMessageContent.SeenContent],
        in chatId: Chat.Id
    ) throws -> Int64? {
        let orders = try contents.compactMap { content in
            try messageOrder(of: content.messageId, in: chatId)
                ?? outgoingOrder(atOrBefore: content.timestamp, in: chatId)
        }
        return orders.max()
    }

    func incomingMessage(
        withId messageId: String,
        orTimestampAtOrBefore timestamp: UInt64,
        in chatId: Chat.Id
    ) throws -> CDChatMessage? {
        let exact: CDChatMessage? = try first(
            for: NSCompoundPredicate(andPredicateWithSubpredicates: [
                NSPredicate.incomingMessages(in: chatId),
                NSPredicate.messages(withIds: [messageId])
            ])
        )
        if let exact { return exact }

        return try newestMessage(
            matching: NSPredicate.incomingMessages(in: chatId, timestampAtOrBefore: Int64(bitPattern: timestamp))
        )
    }
}

private extension NSManagedObjectContext {
    func messageOrder(of messageId: String, in chatId: Chat.Id) throws -> Int64? {
        let message: CDChatMessage? = try first(
            for: NSCompoundPredicate(andPredicateWithSubpredicates: [
                NSPredicate.localMessages(from: chatId),
                NSPredicate.messages(withIds: [messageId])
            ])
        )

        return message?.order
    }

    func outgoingOrder(atOrBefore timestamp: UInt64, in chatId: Chat.Id) throws -> Int64? {
        try newestMessage(
            matching: NSPredicate.postedOutgoingMessages(in: chatId, timestampAtOrBefore: Int64(bitPattern: timestamp))
        )?.order
    }

    func newestMessage(matching predicate: NSPredicate) throws -> CDChatMessage? {
        let request = CDChatMessage.fetchRequest()
        request.predicate = predicate
        request.sortDescriptors = [
            NSSortDescriptor(key: #keyPath(CDChatMessage.order), ascending: false),
            NSSortDescriptor(key: #keyPath(CDChatMessage.timestamp), ascending: false)
        ]
        request.fetchLimit = 1

        return try fetch(request).first
    }
}
