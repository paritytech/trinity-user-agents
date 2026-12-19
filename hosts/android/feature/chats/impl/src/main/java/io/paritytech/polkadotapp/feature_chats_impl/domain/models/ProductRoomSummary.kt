package io.paritytech.polkadotapp.feature_chats_impl.domain.models

import io.paritytech.polkadotapp.feature_chats_api.domain.middleware.bot.ChatPreview
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatExtensionId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessage
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageOrigin
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageReactionContent
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRoomActivityModel
import io.paritytech.polkadotapp.feature_chats_api.domain.model.Order
import io.paritytech.polkadotapp.feature_chats_api.domain.model.extensionOrNull
import io.paritytech.polkadotapp.feature_chats_impl.data.rustchat.toChatMessage
import uniffi.truapi.ChatListLine
import uniffi.truapi.ChatListRow
import uniffi.truapi.ChatPreviewReaction
import uniffi.truapi.ChatRoomBadge
import uniffi.truapi.chatRoomIconText
import uniffi.truapi.decodeChatRoomPreview

/**
 * Applies the core's chat list row rules to a product room summary: its pinning, activity,
 * preview line, badge, unseen reaction and sort time.
 */
internal fun ChatSummary.withListRow(row: ChatListRow?): ChatSummary {
    if (row == null) return this

    val productRow = copy(
        badge = row.summaryBadge(hostBadge = badge),
        order = if (row.pinned) Order.PinToTop else order,
        activity = (row.line as? ChatListLine.Activity)?.v1?.let { ChatRoomActivityModel(it.text, it.ongoing) },
        hasUnseenReaction = row.unseenReaction,
        timestamp = row.productTime?.toLong() ?: timestamp,
        productTime = row.productTime?.toLong() ?: productTime,
    )
    val lineMessage = productRow.lineMessage(row.line) ?: return productRow
    return productRow.copy(preview = ChatPreview.Message(lineMessage))
}

private fun ChatListRow.summaryBadge(hostBadge: ChatSummaryBadge): ChatSummaryBadge = when (val badge = badge) {
    null -> hostBadge
    is ChatRoomBadge.Image -> ChatSummaryBadge.Image(chatRoomIconText(badge.icon))
    is ChatRoomBadge.UnreadCount -> if (badge.count == 0u) {
        ChatSummaryBadge.None
    } else {
        ChatSummaryBadge.DeclaredCount(badge.count.coerceAtMost(Int.MAX_VALUE.toUInt()).toInt())
    }
}

private fun ChatSummary.lineMessage(line: ChatListLine): ChatMessage? {
    val extensionId = chatId.extensionOrNull()?.extensionId ?: return null
    return when (line) {
        is ChatListLine.Message -> line.v1.toChatMessage(chatId, extensionId)
        is ChatListLine.Reaction -> reactionMessage(line.v1, extensionId)
        is ChatListLine.Activity,
        ChatListLine.HostLastMessage,
        -> null
    }
}

private fun ChatSummary.reactionMessage(reaction: ChatPreviewReaction, extensionId: ChatExtensionId): ChatMessage {
    val reactedId = reaction.message?.messageId
        ?: storedPreview?.let { decodeChatRoomPreview(it) }?.lastMessage?.messageId
        ?: ""
    val content = ChatMessageReactionContent(reaction.emoji)
    return ChatMessage(
        id = "$REACTION_PREVIEW_PREFIX$reactedId",
        chatId = chatId,
        timestamp = timestamp,
        origin = if (reaction.byUser) ChatMessageOrigin.User else ChatMessageOrigin.Extension(extensionId),
        content = if (reaction.removed) {
            ChatMessage.Content.ReactionRemoved(reactedId, content)
        } else {
            ChatMessage.Content.Reacted(reactedId, content)
        },
        status = ChatMessage.Status.IS_READ,
        sortOrder = null,
    )
}

private const val REACTION_PREVIEW_PREFIX = "reaction:"
