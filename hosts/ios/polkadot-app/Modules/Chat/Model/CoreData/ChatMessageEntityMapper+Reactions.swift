import CoreData
import Foundation

extension ChatMessageEntityMapper {
    /// A message's reactions are the fold of the chat's reaction rows naming it, so any arrival order converges:
    /// a reaction row folds its target, any other new row folds itself.
    func updateReactions(
        message: Chat.LocalMessage,
        messageState: MessageState,
        messageEntity: CDChatMessage,
        chatEntity: CDChat,
        context: NSManagedObjectContext
    ) throws {
        guard messageState.isNew else { return }

        switch message.content {
        case let .reacted(content),
             let .reactionRemoved(content):
            let target: CDChatMessage? = try context.first(
                for: NSCompoundPredicate(andPredicateWithSubpredicates: [
                    .messages(in: chatEntity),
                    .messages(withIds: [content.messageId])
                ])
            )
            guard let target else { return }
            try foldReactions(of: target, in: chatEntity, context: context)
        default:
            try foldReactions(of: messageEntity, in: chatEntity, context: context)
        }
    }
}

private extension ChatMessageEntityMapper {
    struct ReactionKey: Hashable {
        let emoji: String
        let originType: Int16
        let originKey: String?

        init(emoji: String, originType: Int16, originKey: String?) {
            self.emoji = emoji
            self.originType = originType
            self.originKey = originKey
        }

        init(emoji: String, row: CDChatMessage) {
            self.init(emoji: emoji, originType: row.originType, originKey: row.originKey)
        }
    }

    func foldReactions(of target: CDChatMessage, in chat: CDChat, context: NSManagedObjectContext) throws {
        guard let targetId = target.messageId else { return }

        try indexUnindexedReactionRows(in: chat, context: context)

        let request = CDChatMessage.fetchRequest()
        request.predicate = .reactionRows(in: chat, targeting: targetId)
        request.sortDescriptors = [
            NSSortDescriptor(key: #keyPath(CDChatMessage.order), ascending: true),
            NSSortDescriptor(key: #keyPath(CDChatMessage.timestamp), ascending: true)
        ]

        var fold: [ReactionKey: Int64] = [:]
        for row in try context.fetch(request) {
            switch try Self.getContent(from: row) {
            case let .reacted(content):
                fold[ReactionKey(emoji: content.emoji, row: row)] = row.timestamp
            case let .reactionRemoved(content):
                fold[ReactionKey(emoji: content.emoji, row: row)] = nil
            default:
                continue
            }
        }

        try applyFold(fold, to: target, targetId: targetId, context: context)
    }

    // Rows saved before reactions carried `contentKey` are indexed on first contact, without marking them modified.
    func indexUnindexedReactionRows(in chat: CDChat, context: NSManagedObjectContext) throws {
        let request = CDChatMessage.fetchRequest()
        request.predicate = .unindexedReactionRows(in: chat)

        for row in try context.fetch(request) {
            row.contentKey = try Self.getContent(from: row).contentKey
        }
    }

    func applyFold(
        _ fold: [ReactionKey: Int64],
        to target: CDChatMessage,
        targetId: String,
        context: NSManagedObjectContext
    ) throws {
        let existing = (target.reactions as? Set<CDChatMessageReaction>) ?? []
        var remaining = fold

        for row in existing {
            guard let emoji = row.emoji else { continue }
            let key = ReactionKey(emoji: emoji, originType: row.originType, originKey: row.originKey)
            if remaining.removeValue(forKey: key) == nil {
                context.delete(row)
            }
        }

        for (key, timestamp) in remaining {
            let row = try context.insertNew(CDChatMessageReaction.self)
            row.identifier = Chat.MessageReaction.identifier(
                messageId: targetId,
                emoji: key.emoji,
                originType: key.originType
            )
            row.emoji = key.emoji
            row.originType = key.originType
            row.originKey = key.originKey
            row.timestamp = timestamp
            row.message = target
        }

        // Snapshot subscribers re-map only rows reported as changed; the relationship change alone does not count.
        let key = #keyPath(CDChatMessage.reactions)
        target.willChangeValue(forKey: key)
        target.didChangeValue(forKey: key)
    }
}
