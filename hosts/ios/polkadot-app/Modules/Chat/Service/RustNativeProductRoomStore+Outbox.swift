import Foundation
import TrUAPIHost

/// The messages of the user that cannot reach the product. The core keeps them in its outbox for the signed-in
/// account and sends them; the user retries one, sends the text of a stale one again, or discards one.
extension RustNativeProductRoomStore {
    func feed(productId: String, roomId: String) async throws -> ChatFeed {
        let rows = try await nativeMessages(productId: productId, roomId: roomId, afterOrder: nil, limit: nil)
        return ChatFeed(
            messages: Self.localMessages(
                from: rows,
                chatId: .chatExtension(productId, roomId: roomId),
                productId: productId
            ),
            paging: .complete,
            failedSends: ChatFailedSend.byMessage(in: rows)
        )
    }

    func retryOutboxMessage(productId: String, roomId: String, messageId: String) async throws -> Bool {
        try await handle.retryOutboxMessage(
            productId: try ProductId(productId),
            roomId: roomId,
            messageId: messageId
        )
    }

    func resendStaleText(productId: String, roomId: String, messageId: String) async throws -> Bool {
        try await handle.resendStaleText(
            productId: try ProductId(productId),
            roomId: roomId,
            messageId: messageId
        )
    }

    func discardOutboxMessage(productId: String, roomId: String, messageId: String) async throws -> Bool {
        try await handle.discardOutboxMessage(
            productId: try ProductId(productId),
            roomId: roomId,
            messageId: messageId
        )
    }
}
