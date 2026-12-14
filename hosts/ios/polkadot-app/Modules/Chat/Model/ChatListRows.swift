import Foundation
import TrUAPIHost

/// The chat list with the rules of the core: what each product room shows (`chatListRow`) and the order of all
/// rows (`chatListOrder`). The store gives the host facts of each chat; this applies the declarations of the
/// products to them.
enum ChatListRows {
    static func apply(to chats: [Chat.LocalModel]) -> [Chat.LocalModel] {
        let rows = chats.map(resolve)
        let order = chatListOrder(keys: rows.map(\.key))
        return order.map { rows[Int($0)].chat }
    }
}

private struct ResolvedRow {
    /// The chat as the list shows it.
    let chat: Chat.LocalModel
    let key: ChatListOrderKey
}

private extension ChatListRows {
    static func resolve(_ chat: Chat.LocalModel) -> ResolvedRow {
        guard case .chatExtension = chat.peer, let declarations = chat.roomDeclarations else {
            return ResolvedRow(chat: chat, key: orderKey(of: chat, pinned: false, productTime: nil))
        }

        let row = chatListRow(facts: ChatListRowFacts(
            storedConfig: declarations.config,
            storedPreview: declarations.corePreview,
            layout: chatDeclarationsLayout,
            hostUnreadCount: UInt32(clamping: chat.unreadDisplayMessageCount),
            hostUnseenReaction: chat.hasIncomingReaction
        ))

        return ResolvedRow(
            chat: chat.showing(row, legacyMessage: declarations.legacyPreviewMessage),
            key: orderKey(of: chat, pinned: row.pinned, productTime: row.productTime)
        )
    }

    /// The order uses the newest message that the host stores, not the line that a product declares.
    static func orderKey(of chat: Chat.LocalModel, pinned: Bool, productTime: UInt64?) -> ChatListOrderKey {
        ChatListOrderKey(
            pinned: pinned,
            productTime: productTime,
            messageOrder: chat.message.map { Int64(clamping: $0.order) },
            messageTime: chat.message?.timestamp,
            tieBreak: chat.identifier
        )
    }
}

private extension Chat.LocalModel {
    func showing(_ row: ChatListRow, legacyMessage: Chat.RoomPreviewMessage?) -> Chat.LocalModel {
        var shown = Chat.LocalModel(
            peer: peer,
            message: lineMessage(row, legacyMessage: legacyMessage),
            unreadDisplayMessageCount: row.badge.unreadCount,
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
        shown.roomListDecoration = Chat.RoomListDecoration(activity: activity, badgeImage: row.badge.inlineImage)

        return shown
    }

    /// The message whose preview line the row draws. An activity replaces the line but keeps the date of the
    /// newest message.
    func lineMessage(_ row: ChatListRow, legacyMessage: Chat.RoomPreviewMessage?) -> Chat.LocalMessage? {
        let hostMessage = message ?? legacyMessage?.localMessage(chatId: chatId)

        switch row.line {
        case .hostLastMessage,
             .activity:
            return hostMessage
        case let .message(previewMessage):
            return previewMessage.previewMessage().localMessage(chatId: chatId)
        case let .reaction(reaction):
            return reactionMessage(reaction, timestamp: row.productTime ?? hostMessage?.timestamp ?? 0)
        }
    }

    /// A reaction as the native list draws a reaction message: "<name> reacted 👍" or "You reacted 👍", and the
    /// matching line for a removed reaction.
    func reactionMessage(_ reaction: ChatPreviewReaction, timestamp: Chat.Timestamp) -> Chat.LocalMessage {
        let content = Chat.RemoteMessageContentV1.MessageContent.ReactionContent(
            messageId: reaction.message?.messageId ?? "",
            emoji: reaction.emoji
        )

        return Chat.LocalMessage(
            messageId: "",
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

private extension ChatListBadge {
    var unreadCount: Int {
        if case let .count(count) = self { Int(count) } else { 0 }
    }

    /// This host draws an inline image. It has no loader for a Bulletin image here, so such a badge draws no
    /// image and no count.
    var inlineImage: Data? {
        if case let .image(.inline(data)) = self { data } else { nil }
    }
}
