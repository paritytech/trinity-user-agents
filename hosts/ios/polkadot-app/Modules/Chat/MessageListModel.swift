import Foundation

struct MessageListModel {
    let allMessages: [Chat.LocalMessage]
    let messagesById: [Chat.MessageId: Int]
    let orderedSections: [MessageListSection]
    let messagesBySection: [MessageListSection: [Chat.LocalMessage]]
    /// Messages dated before the day of the section they sit in; their time is hidden to avoid an out-of-order time.
    let outOfDayMessageIds: Set<Chat.MessageId>
    let reactionsByMessageId: [Chat.MessageId: [Chat.MessageReactionAggregate]]
    let latestEditByMessageId: [Chat.MessageId: Chat.EditedMessage]
    let initiallyUnreadMessage: Chat.MessageId?
    let firstUnreadMessageId: Chat.MessageId?
    let oldestNewReactionTargetMessageId: Chat.MessageId?
    let newMessageCount: Int
    /// The state of each end of the window that holds `allMessages`.
    var paging: ChatPagingState = .complete
    /// The messages of the user that cannot reach the product, with what the user can do about each.
    var failedSends: [Chat.MessageId: ChatFailedSend] = [:]
    /// The messages that replies quote and the window does not hold, by their ids. Only a room that pages has them.
    var replyPreviews: [Chat.MessageId: Chat.LocalMessage] = [:]
    /// The product of the room keeps its messages, so the window shows part of them.
    var keptByProduct = false
    var isReady = true

    var hasNewMessages: Bool {
        newMessageCount > 0
    }

    func getMessage(by messageId: Chat.MessageId) -> Chat.LocalMessage? {
        guard let index = messagesById[messageId] else {
            return nil
        }

        return allMessages[index]
    }

    /// What a reply that quotes `messageId` shows: the message of the window, or the quote the product gave for a
    /// message outside it. Nil for a room the host stores that does not hold this one.
    func quote(of messageId: Chat.MessageId) -> MessageQuote? {
        if let message = getMessage(by: messageId) ?? replyPreviews[messageId] {
            return .message(message)
        }
        return keptByProduct ? .unavailable : nil
    }

    func getLatestEdit(for messageId: Chat.MessageId) -> Chat.EditedMessage? {
        latestEditByMessageId[messageId]
    }

    func isEdited(_ messageId: Chat.MessageId) -> Bool {
        latestEditByMessageId[messageId] != nil
    }
}

enum MessageListSection: Hashable {
    case today
    case yesterday
    case other(date: Date)
}

/// What a reply quotes.
enum MessageQuote: Equatable {
    /// The quoted message, from the window or as the product quoted it.
    case message(Chat.LocalMessage)
    /// The window does not hold the message and the product gave no quote: it no longer has the message.
    case unavailable
}
