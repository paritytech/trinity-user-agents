import Foundation
import TrUAPIHost

/// The chat list with the rules of the core: what each product room shows (`chatListRow`) and the order of all
/// rows (`chatListOrder`). The store gives the host facts of each chat; this applies the declarations of the
/// products to them.
///
/// The tie-break of each row is its place in the native order: the fetch order of the store, sorted by
/// `ChatsComparator.lastMessageComparator`. So the rows that sort by a stored message, person chats among them, keep
/// their native relative order, also the rows without a message, such as chat requests, and equal messages
/// still go by `localizedCompare`. Only the declarations of the products move a row.
enum ChatListRows {
    static func apply(to chats: [Chat.LocalModel]) -> [Chat.LocalModel] {
        let ranks = nativeRanks(of: chats)
        let rows = chats.enumerated().map { index, chat in resolve(chat, rank: ranks[index]) }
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
    /// The place of each chat in the native order, by index into `chats`. Rows that the comparator holds equal
    /// keep the order of the store.
    static func nativeRanks(of chats: [Chat.LocalModel]) -> [Int] {
        let nativeOrder = chats.indices.sorted { left, right in
            if ChatsComparator.lastMessageComparator(chat1: chats[left], chat2: chats[right]) {
                return true
            }
            if ChatsComparator.lastMessageComparator(chat1: chats[right], chat2: chats[left]) {
                return false
            }
            return left < right
        }

        var ranks = [Int](repeating: 0, count: chats.count)
        for (rank, index) in nativeOrder.enumerated() {
            ranks[index] = rank
        }
        return ranks
    }

    static func resolve(_ chat: Chat.LocalModel, rank: Int) -> ResolvedRow {
        let tieBreak = rankText(rank)

        guard case .chatExtension = chat.peer, let declarations = chat.roomDeclarations else {
            return ResolvedRow(chat: chat, key: orderKey(of: chat, pinned: false, productTime: nil, tieBreak: tieBreak))
        }

        let row = chatListRow(facts: ChatListRowFacts(
            storedConfig: declarations.config,
            storedPreview: declarations.corePreview,
            layout: chatDeclarationsLayout,
            hostUnseenReaction: chat.hasIncomingReaction
        ))

        return ResolvedRow(
            chat: chat.showing(row, legacyMessage: declarations.legacyPreviewMessage),
            key: orderKey(of: chat, pinned: row.pinned, productTime: row.productTime, tieBreak: tieBreak)
        )
    }

    /// A rank as text whose byte order is the order of the numbers.
    static func rankText(_ rank: Int) -> String {
        let digits = String(rank)
        return String(repeating: "0", count: max(0, 19 - digits.count)) + digits
    }

    /// The order uses the newest message that the host stores, not the line that a product declares.
    static func orderKey(
        of chat: Chat.LocalModel,
        pinned: Bool,
        productTime: UInt64?,
        tieBreak: String
    ) -> ChatListOrderKey {
        ChatListOrderKey(
            pinned: pinned,
            productTime: productTime,
            messageOrder: chat.message.map { Int64(clamping: $0.order) },
            messageTime: chat.message?.timestamp,
            tieBreak: tieBreak
        )
    }
}

private extension Chat.LocalModel {
    func showing(_ row: ChatListRow, legacyMessage: Chat.RoomPreviewMessage?) -> Chat.LocalModel {
        var shown = Chat.LocalModel(
            peer: peer,
            message: lineMessage(row, legacyMessage: legacyMessage),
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
        shown.roomListDecoration = Chat.RoomListDecoration(activity: activity, badgeImage: row.badge.inlineImage)

        return shown
    }

    /// The message whose preview line the row draws. An activity replaces the line but keeps the date of the
    /// newest message. A last message that an earlier build stored as declared comes before the newest stored
    /// message, as a declared message does; the order still uses the stored one.
    func lineMessage(_ row: ChatListRow, legacyMessage: Chat.RoomPreviewMessage?) -> Chat.LocalMessage? {
        let hostMessage = legacyMessage?.localMessage(chatId: chatId) ?? message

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

private extension Optional where Wrapped == ChatRoomBadge {
    /// The count on the row: no declared badge keeps the count of the host, a declared count replaces it (zero
    /// shows no badge), and an image shows no count.
    func unreadCount(host: Int) -> Int {
        switch self {
        case nil: host
        case let .unreadCount(count)?: Int(count)
        case .image?: 0
        }
    }

    /// This host draws an inline image. It has no loader for a Bulletin image here, so such a badge draws no
    /// image and no count.
    var inlineImage: Data? {
        if case let .image(.inline(data))? = self { data } else { nil }
    }
}
