import Foundation
import os

@testable import polkadot_app

final class StubChatMessageClaimer: ChatMessageClaiming {
    private let claimed = OSAllocatedUnfairLock<[Chat.MessageId]>(initialState: [])
    private let batch: [Chat.RemoteMessage]

    init(batch: [Chat.RemoteMessage]) {
        self.batch = batch
    }

    var claimedMessageIds: [Chat.MessageId] {
        claimed.withLock { $0 }
    }

    func claim(
        message: Chat.LocalMessage,
        onExpansion: @escaping MessagesExpansionClosure
    ) async throws {
        claimed.withLock { $0.append(message.messageId) }

        try await onExpansion(batch)
    }
}
