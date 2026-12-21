import Foundation
import TrUAPIHost

/// The chat list with the rules of the core: what each product room shows (`chatListRow`) and the
/// order of all rows (`chatListOrder`). Native chats carry their newest stored order; a Rust
/// product room carries its declared or stored message time and a room-scoped tie-break, so the
/// two stores' local sequence counters are never compared.
enum ChatListRows {
    static func apply(to chats: [Chat.LocalModel]) -> [Chat.LocalModel] {
        let rows = chats.map(resolve)
        let order = chatListOrder(keys: rows.map(\.key))
        return order.map { rows[Int($0)].chat }
    }
}

private struct ResolvedRow {
    let chat: Chat.LocalModel
    let key: ChatListOrderKey
}

private extension ChatListRows {
    static func resolve(_ chat: Chat.LocalModel) -> ResolvedRow {
        let isProductStoreRoom = chat.roomDeclarations != nil
        let tieBreak = isProductStoreRoom ? chat.chatId.rawRepresentation : ""
        let hostPinned = chat.peer.isPinnedToTop

        guard
            case .chatExtension = chat.peer,
            let declarations = chat.roomDeclarations
        else {
            return ResolvedRow(
                chat: chat,
                key: orderKey(
                    of: chat,
                    pinned: hostPinned,
                    productTime: nil,
                    messageOrder: isProductStoreRoom ? nil : chat.message.map { Int64(clamping: $0.order) },
                    tieBreak: tieBreak
                )
            )
        }

        let row = chatListRow(facts: ChatListRowFacts(
            storedConfig: declarations.config,
            storedPreview: declarations.storedPreview,
            hostUnseenReaction: chat.hasIncomingReaction
        ))

        let shown = chat.showing(row)
        return ResolvedRow(
            chat: shown,
            key: orderKey(
                of: chat,
                pinned: row.pinned || hostPinned,
                productTime: row.productTime ?? chat.message?.timestamp ?? chat.createdAt?.toChatTimestamp(),
                messageOrder: nil,
                tieBreak: tieBreak
            )
        )
    }

    static func orderKey(
        of chat: Chat.LocalModel,
        pinned: Bool,
        productTime: UInt64?,
        messageOrder: Int64?,
        tieBreak: String
    ) -> ChatListOrderKey {
        ChatListOrderKey(
            pinned: pinned,
            productTime: productTime,
            messageOrder: messageOrder,
            messageTime: chat.message?.timestamp,
            tieBreak: tieBreak
        )
    }
}

private extension Chat.LocalModel {
    func showing(_ row: ChatListRow) -> Chat.LocalModel {
        var shown = Chat.LocalModel(
            peer: peer,
            message: lineMessage(row),
            unreadDisplayMessageCount: row.badge.unreadCount(host: unreadDisplayMessageCount),
            hasIncomingReaction: row.unseenReaction,
            createdAt: createdAt,
            roomMetadata: roomMetadata,
            peerSeenOrder: peerSeenOrder,
            roomFooter: roomFooter,
            roomDeclarations: roomDeclarations
        )

        let activity: Chat.RoomActivity? =
            if case let .activity(activity) = row.line {
                Chat.RoomActivity(text: activity.text, ongoing: activity.ongoing)
            } else {
                nil
            }
        shown.roomListDecoration = Chat.RoomListDecoration(
            activity: activity,
            badgeImage: row.badge.inlineImage
        )
        return shown
    }

    func lineMessage(_ row: ChatListRow) -> Chat.LocalMessage? {
        switch row.line {
        case .hostLastMessage,
             .activity:
            return message
        case let .message(previewMessage):
            return previewMessage.previewMessage(productId: chatId.extensionId ?? "")
                .localMessage(chatId: chatId)
        case let .reaction(reaction):
            return reactionMessage(reaction, timestamp: row.productTime ?? message?.timestamp ?? 0)
        }
    }

    func reactionMessage(_ reaction: ChatPreviewReaction, timestamp: Chat.Timestamp) -> Chat.LocalMessage {
        let content = Chat.RemoteMessageContentV1.MessageContent.ReactionContent(
            messageId: reaction.message?.messageId ?? "",
            emoji: reaction.emoji
        )
        return Chat.LocalMessage(
            messageId: "reaction:\(reaction.message?.messageId ?? "")",
            chatId: chatId,
            origin: reaction.byUser ? .user : .chatExtension(chatId.extensionId ?? ""),
            creationSource: .localDevice,
            status: reaction.byUser ? .outgoing(.sent) : .incoming(.seen),
            timestamp: timestamp,
            content: reaction.removed ? .reactionRemoved(content) : .reacted(content),
            reactions: [],
            compactionId: nil,
            relatedMessages: []
        )
    }
}

private extension Optional where Wrapped == ChatRoomBadge {
    /// A declared count replaces the host's count (zero shows no badge); an image adds no count.
    func unreadCount(host: Int) -> Int {
        switch self {
        case nil: host
        case let .unreadCount(count)?: Int(count)
        case .image?: 0
        }
    }

    var inlineImage: Data? {
        if case let .image(.inline(data))? = self { data } else { nil }
    }
}
