import Foundation
import TrUAPIHost

// Maps the Chat Extension v2 values of the bindings to the values of the chat store, and back where the core reads
// a value. The notification extension does not link the bindings, so the store also keeps plain columns.

/// The layout of the declaration bytes that this host stores.
let chatDeclarationsLayout = ChatDeclarationsLayout.wire

extension Chat.RoomPreviewUpdate {
    /// The preview in the bytes of the core, with its plain parts for the columns that the app badge reads.
    init(chatId: Chat.Id, preview: ChatRoomPreview) {
        self.init(
            chatId: chatId,
            storedPreview: encodeChatRoomPreview(preview: preview, layout: chatDeclarationsLayout),
            preview: Chat.RoomPreview(preview)
        )
    }
}

extension Chat.RoomPreview {
    init(_ preview: ChatRoomPreview) {
        self.init(
            timestamp: preview.timestamp.map { Int64(clamping: $0) },
            badge: preview.badge.map(Chat.RoomBadge.init) ?? .hostDefault,
            // The native chat list draws the heart for a reaction that the user did not see, and does not count it
            // in the unread badge.
            unseenReaction: preview.unseenReactions > 0,
            pinned: preview.pinned,
            activity: preview.activity.map { Chat.RoomActivity(text: $0.text, ongoing: $0.ongoing) }
        )
    }

    /// The preview of the columns alone, for a room whose stored bytes an earlier build wrote. It has no last
    /// message and no reaction, which the columns do not keep.
    var wireValue: ChatRoomPreview {
        ChatRoomPreview(
            timestamp: timestamp.map { UInt64(clamping: $0) },
            badge: badge.wireValue,
            lastMessage: nil,
            lastReaction: nil,
            unseenReactions: unseenReaction ? 1 : 0,
            pinned: pinned,
            activity: activity.map { ChatRoomActivity(text: $0.text, ongoing: $0.ongoing) }
        )
    }
}

extension Chat.RoomBadge {
    init(_ badge: ChatRoomBadge) {
        switch badge {
        case let .unreadCount(count): self = .unreadCount(Int32(clamping: count))
        case let .image(icon): self = .image(chatRoomIconText(icon: icon))
        }
    }

    /// The text form of an icon names an inline `data:` image or a Bulletin CID. An empty text names no image.
    var wireValue: ChatRoomBadge? {
        switch self {
        case .hostDefault:
            nil
        case let .unreadCount(count):
            .unreadCount(count: UInt32(clamping: count))
        case let .image(icon) where icon.hasPrefix("data:"):
            icon.inlineImageData.map { .image(icon: .inline($0)) }
        case let .image(icon):
            icon.isEmpty ? nil : .image(icon: .bulletin(icon))
        }
    }
}

extension Chat.RoomDeclarations {
    /// The preview bytes that the core reads. Bytes of an earlier build give the preview of the columns.
    var corePreview: Data {
        if let storedPreview, decodeChatRoomPreview(bytes: storedPreview, layout: chatDeclarationsLayout) != nil {
            return storedPreview
        }

        return encodeChatRoomPreview(preview: preview.wireValue, layout: chatDeclarationsLayout)
    }

    /// The last message that an earlier build stored with the preview.
    var legacyPreviewMessage: Chat.RoomPreviewMessage? {
        storedPreview.flatMap(Chat.RoomPreviewMessage.decodedIfLegacy)
    }

    /// The configuration that applies: the declared one, or the default when none decodes.
    var effectiveConfig: ChatRoomConfig {
        config.flatMap { decodeChatRoomConfig(bytes: $0) } ?? .hostDefault
    }
}
