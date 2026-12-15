import TrUAPIHost
@testable import polkadot_app

/// Drives the feed store as the core does, with the write a test names: reads a snapshot of the room, then asks
/// for `write` with that snapshot. In production the core's rules decide the write, and they are tested in Rust;
/// a test here checks what the store reads and what it makes of a write.
extension ChatHostBridge {
    func write(_ write: ChatFeedWrite, of update: ChatFeedUpdate, roomId: String = "lobby") async throws
        -> ChatFeedApplyOutcome {
        let read = update.feedRead
        let expected = try await readFeed(roomId: roomId, read: read)
        return try await applyFeed(
            roomId: roomId,
            apply: ChatFeedApply(read: read, expected: expected, write: write, update: update)
        )
    }
}

extension ChatFeedUpdate {
    /// The ids the core reads for this update: the message it names and the message it replies to.
    var feedRead: ChatFeedRead {
        switch self {
        case let .new(message), let .replaced(message):
            ChatFeedRead(messageId: message.messageId, replyTo: message.reply?.messageId)
        case let .edited(messageId, _, _),
             let .reactionPlaced(messageId, _, _),
             let .reactionRemoved(messageId, _, _),
             let .statusChanged(messageId, _),
             let .deleted(messageId):
            ChatFeedRead(messageId: messageId, replyTo: nil)
        }
    }
}
