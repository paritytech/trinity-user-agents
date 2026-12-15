import Foundation
import TrUAPIHost

// Maps the Chat Extension v2 values of the bindings to the values of the chat store. The notification extension does
// not link the bindings, so the store also keeps the badge in plain columns.

extension Chat.RoomPreviewUpdate {
    /// The preview in the bytes of the core, with the badge for the columns that the app badge reads.
    init(chatId: Chat.Id, preview: ChatRoomPreview) {
        self.init(
            chatId: chatId,
            storedPreview: encodeChatRoomPreview(preview: preview),
            badge: preview.badge.map(Chat.RoomBadge.init) ?? .hostDefault
        )
    }
}

extension Chat.RoomBadge {
    init(_ badge: ChatRoomBadge) {
        switch badge {
        case let .unreadCount(count): self = .unreadCount(Int32(clamping: count))
        case .image: self = .image
        }
    }
}

extension Chat.RoomDeclarations {
    /// The configuration that applies: the declared one, or the default when none decodes.
    var effectiveConfig: ChatRoomConfig {
        config.flatMap { decodeChatRoomConfig(bytes: $0) } ?? .hostDefault
    }
}
