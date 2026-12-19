import Foundation

/// The paging and jump parts of the room screen.
extension ChatInteractor {
    func loadOlderMessages() {
        Task { [engine] in
            await engine.loadOlderMessages()
        }
    }

    func loadNewerMessages() {
        Task { [engine] in
            await engine.loadNewerMessages()
        }
    }

    func jump(to messageId: Chat.MessageId) {
        Task { [weak self, engine] in
            let found = await engine.jump(to: messageId)
            await self?.presenter?.didJump(to: messageId, found: found)
        }
    }
}
