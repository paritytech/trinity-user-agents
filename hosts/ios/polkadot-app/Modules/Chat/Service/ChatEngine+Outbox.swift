import Foundation

/// The core checks each action against the current session and failure at tap time.
protocol ChatOutboxActions {
    func retryFailedSend(messageId: Chat.MessageId) async -> Bool
    func discardFailedSend(messageId: Chat.MessageId) async -> Bool
    func sendFailedTextAgain(messageId: Chat.MessageId) async -> Bool
}

/// The messages of the user that cannot reach the product, in a room the Rust chat store serves. The core keeps
/// them in its outbox, whoever stores the room's messages, and the window or the stored messages show them.
extension ChatEngine {
    func retryFailedSend(messageId: Chat.MessageId) async -> Bool {
        await actOnFailedSend("retry") { store, ref in
            try await store.retryOutboxMessage(productId: ref.productId, roomId: ref.roomId, messageId: messageId)
        }
    }

    func discardFailedSend(messageId: Chat.MessageId) async -> Bool {
        await actOnFailedSend("discard") { store, ref in
            try await store.discardOutboxMessage(productId: ref.productId, roomId: ref.roomId, messageId: messageId)
        }
    }

    func sendFailedTextAgain(messageId: Chat.MessageId) async -> Bool {
        await actOnFailedSend("send as new") { store, ref in
            try await store.resendStaleText(productId: ref.productId, roomId: ref.roomId, messageId: messageId)
        }
    }

    private func actOnFailedSend(
        _ action: String,
        _ perform: (any ProductRoomStoring, ProductRoomRef) async throws -> Bool
    ) async -> Bool {
        guard let ref = rustRoomRef else { return false }
        do {
            return try await perform(try roomStoreProvider.store(), ref)
        } catch {
            logger.error("Can't \(action) a failed message: \(error)")
            return false
        }
    }
}
