import Foundation

extension Chat {
    /// What a product declared for one of its rooms, kept by the Rust chat
    /// store. The chat list and room screen draw it without the product worker.
    struct RoomDeclarations: Equatable {
        let config: Data?
        let configGeneration: Int64
        let storedPreview: Data?
        let placeholder: String?
    }

    /// A line that the chat list shows for a room in place of its last message,
    /// for example "Ben is typing".
    struct RoomActivity: Equatable {
        let text: String
        let ongoing: Bool
    }

    /// The newest message of a room that the product declares, which the chat
    /// list draws as the preview line.
    struct RoomPreviewMessage: Equatable {
        let messageId: MessageId
        let status: LocalMessage.Status
        let timestamp: Timestamp
        let content: LocalMessage.Content
        let relatedMessages: [RelatedLocalMessage]

        func localMessage(chatId: Chat.Id) -> LocalMessage {
            LocalMessage(
                messageId: messageId,
                chatId: chatId,
                origin: status.isOutgoing ? .user : .chatExtension(chatId.extensionId ?? ""),
                creationSource: .localDevice,
                status: status,
                timestamp: timestamp,
                content: content,
                reactions: [],
                compactionId: nil,
                relatedMessages: relatedMessages
            )
        }
    }

    /// What the chat list draws for a product room besides its last message
    /// and unread count, as the core decides it from the declarations.
    struct RoomListDecoration: Equatable {
        let activity: RoomActivity?
        let badgeImage: Data?
    }
}
