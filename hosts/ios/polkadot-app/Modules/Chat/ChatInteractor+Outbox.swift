import Foundation

/// What the user does with a message of theirs that cannot reach the product.
extension ChatInteractor {
    func retryFailedSend(messageId: Chat.MessageId) {
        Task { [engine] in
            _ = await engine.retryFailedSend(messageId: messageId)
        }
    }

    func sendFailedTextAgain(messageId: Chat.MessageId) {
        Task { [engine] in
            _ = await engine.sendFailedTextAgain(messageId: messageId)
        }
    }

    func discardFailedSend(messageId: Chat.MessageId) {
        Task { [engine] in
            _ = await engine.discardFailedSend(messageId: messageId)
        }
    }
}
