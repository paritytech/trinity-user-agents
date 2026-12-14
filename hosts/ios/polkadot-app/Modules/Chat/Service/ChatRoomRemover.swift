import CoreData
import Foundation
import Operation_iOS
import StructuredConcurrency
import TrUAPIHost

protocol ChatRoomRemoving: Sendable {
    /// Removes a product room and everything that the host keeps for it. An id of no room changes nothing.
    func removeRoom(_ chatId: Chat.Id) async throws
}

/// Removes a product room in one transaction, as the core decides (`decideChatRoomDelete`). The cascade rules of
/// the model remove the messages, their reactions, the unread marks, the declarations and the footer with the
/// chat. The extension history of the room has no relationship to the chat, so the remover deletes it by the chat
/// id. The chat id holds the product id, so a room of another product with the same room id is never found.
final class ChatRoomRemover: ChatRoomRemoving, @unchecked Sendable {
    private let databaseService: CoreDataServiceProtocol

    init(databaseService: CoreDataServiceProtocol) {
        self.databaseService = databaseService
    }

    func removeRoom(_ chatId: Chat.Id) async throws {
        try await databaseService.performWrite { context in
            let chat: CDChat? = try context.first(for: .chat(for: chatId.rawRepresentation))

            switch decideChatRoomDelete(hostedByProduct: chat != nil) {
            case .delete:
                if let chat {
                    try Self.delete(chat, chatId: chatId, in: context)
                }
            case .nothingToDelete:
                break
            }
        }
    }
}

private extension ChatRoomRemover {
    static func delete(_ chat: CDChat, chatId: Chat.Id, in context: NSManagedObjectContext) throws {
        let historyRequest: NSFetchRequest<CDChatExtensionHistory> = CDChatExtensionHistory.fetchRequest()
        historyRequest.predicate = .chatExtensionHistoryForChat(chatId)
        historyRequest.includesPropertyValues = false

        for history in try context.fetch(historyRequest) {
            context.delete(history)
        }

        context.delete(chat)
    }
}
