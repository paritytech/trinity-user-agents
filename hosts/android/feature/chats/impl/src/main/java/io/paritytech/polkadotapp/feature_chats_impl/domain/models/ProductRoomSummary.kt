package io.paritytech.polkadotapp.feature_chats_impl.domain.models

import io.paritytech.polkadotapp.feature_chats_api.domain.extension.ExternalExtension
import io.paritytech.polkadotapp.feature_chats_api.domain.middleware.bot.ChatPreview
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatExtensionId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessage
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageOrigin
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageReactionContent
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRoomActivityModel
import io.paritytech.polkadotapp.feature_chats_api.domain.model.Order
import io.paritytech.polkadotapp.feature_chats_api.domain.model.extensionOrNull
import io.paritytech.polkadotapp.feature_chats_api.domain.productRoom.ProductRoomRules
import io.paritytech.polkadotapp.feature_chats_impl.domain.messageSource.toChatMessage
import io.paritytech.polkadotapp.feature_chats_impl.domain.roomPolicy.ChatRoomPolicy
import uniffi.truapi.ChatListBadge
import uniffi.truapi.ChatListLine
import uniffi.truapi.ChatListRow
import uniffi.truapi.ChatPreviewReaction
import uniffi.truapi.chatRoomIconText
import uniffi.truapi.decodeChatRoomPreview

/** The unread count that the host keeps for the row, which a product can replace. */
internal val ChatSummary.hostUnreadCount: Int
    get() = (badge as? ChatSummaryBadge.Unread)?.count ?: 0

/** The chat list row of a product room, as the core's chat list rules give it. */
internal fun ChatSummary.listRow(policy: ChatRoomPolicy?): ChatListRow? =
    policy?.listRow(hostUnreadCount = hostUnreadCount, hostUnseenReaction = hasUnseenReaction)

/**
 * The row of a product room as [row] gives it: the badge, the pinning, the time, the unseen reaction and the line. A
 * line that is a message of the product draws through [extension], the extension of the room.
 */
internal fun ChatSummary.withListRow(row: ChatListRow?, policy: ChatRoomPolicy?, extension: ExternalExtension?): ChatSummary {
    if (row == null || policy == null) return this

    val productRow = copy(
        badge = row.summaryBadge(hostBadge = badge),
        order = if (row.pinned) Order.PinToTop else order,
        activity = (row.line as? ChatListLine.Activity)?.v1?.let { ChatRoomActivityModel(it.text, it.ongoing) },
        hasUnseenReaction = row.unseenReaction,
        timestamp = row.productTime?.toLong() ?: timestamp,
    )
    val lineMessage = productRow.lineMessage(row.line, policy, extension) ?: return productRow
    return productRow.copy(preview = ChatPreview.Message(lineMessage))
}

// Without a declared badge, the row keeps the badge of the host, which the core counted from.
private fun ChatListRow.summaryBadge(hostBadge: ChatSummaryBadge): ChatSummaryBadge = when (val badge = badge) {
    is ChatListBadge.Image -> ChatSummaryBadge.Image(chatRoomIconText(badge.icon))
    is ChatListBadge.Count -> if (declaredUnread != null) ChatSummaryBadge.DeclaredCount(badge.count.toBadgeCount()) else hostBadge
    ChatListBadge.None -> if (declaredUnread != null) ChatSummaryBadge.None else hostBadge
}

// A declared count can be any u32; the badge holds an Int, so a count above Int.MAX_VALUE shows as Int.MAX_VALUE.
private fun UInt.toBadgeCount(): Int = coerceAtMost(Int.MAX_VALUE.toUInt()).toInt()

private fun ChatSummary.lineMessage(line: ChatListLine, policy: ChatRoomPolicy, extension: ExternalExtension?): ChatMessage? {
    val extensionId = chatId.extensionOrNull()?.extensionId ?: return null
    return when (line) {
        is ChatListLine.Message -> extension?.productRoomMessage(line.v1)?.toChatMessage(chatId, extensionId, isUnread = false)
        is ChatListLine.Reaction -> reactionMessage(line.v1, policy, extensionId)
        is ChatListLine.Activity -> null
        ChatListLine.HostLastMessage -> policy.legacyPreview?.lastMessage?.toChatMessage(chatId, extensionId, isUnread = false)
    }
}

// The row says "reacted" or "removed reaction" at the time of the room, on the message the reaction is on or, when the
// product does not have it any more, on the newest message.
private fun ChatSummary.reactionMessage(reaction: ChatPreviewReaction, policy: ChatRoomPolicy, extensionId: ChatExtensionId): ChatMessage {
    val reactedId = reaction.message?.messageId
        ?: policy.legacyPreview?.lastReaction?.message?.messageId
        ?: policy.legacyPreview?.lastMessage?.messageId
        ?: policy.storedPreview?.let { decodeChatRoomPreview(it.value, ProductRoomRules.layout) }?.lastMessage?.messageId
        ?: ""
    val content = ChatMessageReactionContent(reaction.emoji)
    return ChatMessage(
        id = "$REACTION_PREVIEW_PREFIX$reactedId",
        chatId = chatId,
        timestamp = timestamp,
        origin = if (reaction.byUser) ChatMessageOrigin.User else ChatMessageOrigin.Extension(extensionId),
        content = if (reaction.removed) ChatMessage.Content.ReactionRemoved(reactedId, content) else ChatMessage.Content.Reacted(reactedId, content),
        status = ChatMessage.Status.IS_READ,
        // Not a stored row: the store order only gives the seen ticks of a person chat.
        sortOrder = null,
    )
}

private const val REACTION_PREVIEW_PREFIX = "reaction:"
