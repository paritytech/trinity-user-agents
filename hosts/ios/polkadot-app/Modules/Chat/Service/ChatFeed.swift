import Foundation

/// What the chat screen shows of a room: its messages, oldest first, and the state of each end of the window that
/// holds them.
struct ChatFeed {
    let messages: [Chat.LocalMessage]
    let paging: ChatPagingState
    /// The messages of the user that cannot reach the product, by message id, with what the user can do about each.
    var failedSends: [Chat.MessageId: ChatFailedSend] = [:]
    /// The messages that replies quote and the window does not hold, as the product quoted them, by their ids.
    var replyPreviews: [Chat.MessageId: Chat.LocalMessage] = [:]
    /// The product of the room keeps its messages: the feed is the window the core holds.
    var keptByProduct = false
    var isReady = true
    var unseenReactionTargets: [Chat.MessageId] = []

    /// A room that holds every message it shows.
    static func complete(_ messages: [Chat.LocalMessage]) -> ChatFeed {
        ChatFeed(messages: messages, paging: .complete)
    }
}

/// The state of each end of the window of a room. A room whose product keeps its messages pages; every other room
/// holds all its messages.
struct ChatPagingState: Equatable {
    enum Edge: Equatable {
        /// A page for this end is on its way.
        case loading
        /// The room has more messages past this end.
        case more
        /// The room has no message past this end.
        case end
        /// The last page for this end failed. The screen asks it again when the user scrolls there.
        case failed
    }

    let older: Edge
    let newer: Edge

    static let complete = ChatPagingState(older: .end, newer: .end)
}
