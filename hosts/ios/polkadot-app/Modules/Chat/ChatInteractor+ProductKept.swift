import Foundation

/// What the room screen asks of a room whose product keeps its messages.
extension ChatInteractor {
    func deleteMessage(messageId: String) {
        Task { [engine] in await engine.deleteProductKeptMessage(messageId: messageId) }
    }
}
