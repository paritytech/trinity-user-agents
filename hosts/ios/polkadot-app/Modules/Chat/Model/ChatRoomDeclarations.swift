import Foundation
import SubstrateSdk

extension Chat {
    /// What a product declares for one of its rooms. The host keeps it in
    /// `CDChatRoomMetadata`, so the chat list can draw the room without the product worker.
    ///
    /// The core encodes and reads the configuration and the preview (`ChatDeclarationsLayout.wire`), so this
    /// value keeps their stored bytes. The notification extension does not link the core, so the store also
    /// keeps the badge and the other plain parts of the preview in their own columns, which the app badge reads.
    struct RoomDeclarations: Equatable {
        /// The stored configuration bytes. Nil means that the product declared nothing.
        let config: Data?
        /// Goes up by one at each configuration change that the product makes, so an open room reloads its policy.
        let configGeneration: Int64
        /// The stored preview bytes: the preview of the core, or the last message of an earlier build.
        let storedPreview: Data?
        /// The plain parts of the preview, from their own columns.
        let preview: RoomPreview
        /// The text that the room screen shows while the room has no messages. Nil shows nothing.
        let placeholder: String?
    }

    /// The plain parts of a room preview that the store keeps in their own columns.
    struct RoomPreview: Equatable {
        /// The sort key in milliseconds since the Unix epoch. Nil uses the time of the last message.
        let timestamp: Int64?
        let badge: RoomBadge
        /// The contact reacted to a message, and the user did not see the reaction yet.
        let unseenReaction: Bool
        /// The chat list shows the room above the rooms that are not pinned.
        let pinned: Bool
        /// A line that replaces the preview line. Nil draws the preview line of the last message.
        let activity: RoomActivity?

        /// The preview of a room whose product set none: the host draws the last message.
        static let hostDefault = RoomPreview(
            timestamp: nil,
            badge: .hostDefault,
            unseenReaction: false,
            pinned: false,
            activity: nil
        )
    }

    /// A line that the chat list shows for a room in place of its last message, for example "Ben is typing".
    struct RoomActivity: Equatable {
        let text: String
        /// The activity continues, so the chat list animates the line.
        let ongoing: Bool
    }

    /// The newest message of a room that the product declares, which the chat list draws as the preview line.
    struct RoomPreviewMessage: Equatable {
        let messageId: MessageId
        let status: LocalMessage.Status
        let timestamp: Timestamp
        let content: LocalMessage.Content
        /// The edits of the message, which the native preview line reads.
        let relatedMessages: [RelatedLocalMessage]

        /// The last message of the chat list.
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

    enum RoomBadge: Equatable {
        /// The host counts the unread messages.
        case hostDefault
        /// Zero shows no badge.
        case unreadCount(Int32)
        /// An image in place of the unread count, in the text form of a room icon.
        case image(String)
    }

    /// What the chat list draws for a product room besides its last message and its unread count, as the core
    /// decides it from the declarations.
    struct RoomListDecoration: Equatable {
        /// The line that replaces the preview line.
        let activity: RoomActivity?
        /// The bytes of an inline image that replaces the unread count.
        let badgeImage: Data?
    }
}

extension Chat {
    /// What `set_room_metadata` does to the icon of a room.
    enum RoomIconChange: Equatable {
        /// The room keeps its current icon.
        case keep
        /// The room shows this icon. Nil removes the icon.
        case replace(String?)
    }

    /// Replaces the name and the placeholder of a room, and changes its icon as `icon` tells.
    struct RoomNameUpdate {
        let chatId: Chat.Id
        let name: String
        let icon: RoomIconChange
        let placeholder: String?
    }

    /// Replaces the preview of a room: the bytes of the core and the plain columns. Nil bytes clear the preview.
    struct RoomPreviewUpdate {
        let chatId: Chat.Id
        let storedPreview: Data?
        let preview: RoomPreview
    }
}
