import Foundation
import Operation_iOS
import AsyncExtensions

protocol ChatExtensionActionContextProtocol {
    func getMessage(messageId: Chat.MessageId) async throws -> Chat.LocalMessage?
}

final class ChatExtensionActionContext {
    let messageRepository: AnyDataProviderRepository<Chat.LocalMessage>
    let rustRoom: ProductRoomRef?
    let roomStoreProvider: ProductChatStoreProvider

    init(
        messageRepository: AnyDataProviderRepository<Chat.LocalMessage>,
        rustRoom: ProductRoomRef? = nil,
        roomStoreProvider: ProductChatStoreProvider = .shared
    ) {
        self.messageRepository = messageRepository
        self.rustRoom = rustRoom
        self.roomStoreProvider = roomStoreProvider
    }
}

extension ChatExtensionActionContext: ChatExtensionActionContextProtocol {
    func getMessage(messageId: Chat.MessageId) async throws -> Chat.LocalMessage? {
        if let rustRoom {
            let store = try roomStoreProvider.store()
            return try await store.message(
                productId: rustRoom.productId,
                roomId: rustRoom.roomId,
                messageId: messageId
            )
        }

        return try await messageRepository.fetchOperation(
            by: { messageId },
            options: RepositoryFetchOptions()
        )
        .asyncExecute()
    }
}
