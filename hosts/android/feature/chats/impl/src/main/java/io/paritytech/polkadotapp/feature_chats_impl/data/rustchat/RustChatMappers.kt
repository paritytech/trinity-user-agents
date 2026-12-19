package io.paritytech.polkadotapp.feature_chats_impl.data.rustchat

import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatExtensionId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessage
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageOrigin
import io.paritytech.polkadotapp.feature_chats_api.domain.model.MessageRevision
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ProductsMessageContent
import io.paritytech.polkadotapp.feature_chats_api.presentation.model.ChatMessageUiModel
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatFailedSend
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatMessagePage
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatPagingState
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ReplyQuotes
import uniffi.truapi.ChatMediaItem
import uniffi.truapi.ChatMessageAuthor
import uniffi.truapi.ChatMessageBody
import uniffi.truapi.ChatMessageStatus
import uniffi.truapi.ChatOutboxFailure
import uniffi.truapi.ChatOutboxStatus
import uniffi.truapi.ChatPreviewMessage
import uniffi.truapi.ChatReplyPreview
import uniffi.truapi.NativeChatMessage
import uniffi.truapi.NativeProductRoomEdge
import uniffi.truapi.NativeProductRoomMessage
import uniffi.truapi.NativeProductRoomReadiness
import uniffi.truapi.NativeProductRoomWindow

internal fun ChatMessageBody.toChatContent(
    extensionId: ChatExtensionId,
    request: Boolean = false,
): ChatMessage.Content {
    val content = when (this) {
        is ChatMessageBody.Text -> ChatMessage.Content.Text(text)
        is ChatMessageBody.RichText -> if (media.isEmpty()) {
            ChatMessage.Content.Text(text.orEmpty())
        } else {
            previewText()?.let { ChatMessage.Content.Text(it) } ?: ChatMessage.Content.Unsupported(ByteArray(0))
        }
        is ChatMessageBody.Custom -> ChatMessage.Content.Custom(
            rendererId = extensionId,
            content = Result.success(ProductsMessageContent(message.messageType, message.payload.toDataByteArray(), alt)),
        )
        else -> ChatMessage.Content.Unsupported(ByteArray(0))
    }
    if (!request) return content
    return when (content) {
        is ChatMessage.Content.Text -> ChatMessage.Content.ChatRequest(ChatMessage.Content.RichText(content.text, emptyList()))
        else -> content
    }
}

// The host does not fetch the media of a body yet, so a media body reads as its caption, or as the alt text
// of its first media item that has one.
internal fun ChatMessageBody.RichText.previewText(): String? =
    text?.takeIf { it.isNotBlank() } ?: media.firstNotNullOfOrNull { it.alt() }

private fun ChatMediaItem.alt(): String? = when (this) {
    is ChatMediaItem.Image -> meta.alt
    is ChatMediaItem.Video -> meta.alt
    is ChatMediaItem.File -> meta.alt
}

internal fun ChatMessageStatus.toAppChatStatus(): ChatMessage.Status = when (this) {
    ChatMessageStatus.PREPARING -> ChatMessage.Status.PROCESSING
    ChatMessageStatus.SENT -> ChatMessage.Status.IS_SENT
    ChatMessageStatus.DELIVERED -> ChatMessage.Status.IS_DELIVERED
    ChatMessageStatus.READ -> ChatMessage.Status.IS_READ
    ChatMessageStatus.FAILED -> ChatMessage.Status.DELIVERY_FAILED
}

internal fun NativeChatMessage.toChatMessage(chatId: ChatId, extensionId: ChatExtensionId): ChatMessage {
    val fromUser = author == ChatMessageAuthor.USER
    return ChatMessage(
        id = messageId,
        chatId = chatId,
        timestamp = timestamp.toLong(),
        origin = if (fromUser) ChatMessageOrigin.User else ChatMessageOrigin.Extension(extensionId),
        content = body.toChatContent(extensionId, request),
        status = if (fromUser) status.toAppChatStatus() else if (unread) ChatMessage.Status.NEW else ChatMessage.Status.IS_READ,
        sortOrder = null,
        replyToMessageId = replyToMessageId,
    )
}

internal fun ChatPreviewMessage.toChatMessage(chatId: ChatId, extensionId: ChatExtensionId): ChatMessage {
    val fromUser = origin.participantId == USER_PARTICIPANT
    return ChatMessage(
        id = messageId,
        chatId = chatId,
        timestamp = timestamp.toLong(),
        origin = if (fromUser) ChatMessageOrigin.User else ChatMessageOrigin.Extension(extensionId),
        content = body.toChatContent(extensionId, request),
        status = status.toAppChatStatus(),
        sortOrder = null,
        replyToMessageId = replyTo,
    )
}

/** The messages of the window, newest first as the feed lists them. */
internal fun NativeProductRoomWindow.toChatMessages(chatId: ChatId, extensionId: ChatExtensionId): List<ChatMessage> =
    messages.map { it.toChatMessage(chatId, extensionId) }.asReversed()

internal fun NativeProductRoomWindow.toMessagePage(chatId: ChatId, extensionId: ChatExtensionId): ChatMessagePage =
    ChatMessagePage(toChatMessages(chatId, extensionId), isReady = readiness == NativeProductRoomReadiness.READY)

/** The reactions of the window's messages, one summary per emoji, for the messages that have any. */
internal fun NativeProductRoomWindow.toReactionSummaries(): Map<ChatMessageId, List<ChatMessageUiModel.Reaction>> =
    messages
        .filter { it.message.reactions.isNotEmpty() }
        .associate { shown ->
            shown.message.messageId to shown.message.reactions.map { summary ->
                ChatMessageUiModel.Reaction(
                    count = summary.count.toInt(),
                    emoji = summary.emoji,
                    reactedByUser = summary.reactedByUser,
                )
            }
        }

/** The edit marks of the window's edited messages, as the store answers them for a room it keeps. */
internal fun NativeProductRoomWindow.toRevisions(chatId: ChatId, extensionId: ChatExtensionId): Map<ChatMessageId, MessageRevision> =
    messages
        .filter { it.message.editedAt != null }
        .associate { shown ->
            val message = shown.message
            message.messageId to MessageRevision(
                messageId = message.messageId,
                content = message.body.toChatContent(extensionId, message.request),
                chatId = chatId,
                timestamp = message.editedAt?.toLong() ?: message.timestamp.toLong(),
            )
        }

internal fun NativeProductRoomWindow.toPaging(): ChatPagingState =
    ChatPagingState(older = older.toEdge(), newer = newer.toEdge())

/** The messages of the user in the window that cannot reach the product, with what the user can do about each. */
internal fun NativeProductRoomWindow.toFailedSends(): Map<ChatMessageId, ChatFailedSend> =
    messages
        .filter { it.message.origin.participantId == USER_PARTICIPANT && it.message.status == ChatMessageStatus.FAILED }
        .mapNotNull { shown -> shown.outbox?.toFailedSend(shown.message.body)?.let { shown.message.messageId to it } }
        .toMap()

/** The messages of the user among these that cannot reach the product, with what the user can do about each. */
internal fun List<NativeChatMessage>.toFailedSends(): Map<ChatMessageId, ChatFailedSend> =
    filter { it.author == ChatMessageAuthor.USER && it.status == ChatMessageStatus.FAILED }
        .mapNotNull { message -> message.outbox?.toFailedSend(message.body)?.let { message.messageId to it } }
        .toMap()

/** Null for a message on its way: the core sends it again by itself. */
private fun ChatOutboxStatus.toFailedSend(body: ChatMessageBody): ChatFailedSend? = when (this) {
    is ChatOutboxStatus.Sending -> null
    is ChatOutboxStatus.Failed -> ChatFailedSend(
        canRetry = retryable,
        canSendAgain = failure is ChatOutboxFailure.Stale && body is ChatMessageBody.Text,
    )
}

/** What the window's replies quote outside it: the quote the product gave, or that it no longer has the message. */
internal fun NativeProductRoomWindow.toReplyQuotes(chatId: ChatId, extensionId: ChatExtensionId): ReplyQuotes {
    val held = messages.mapTo(HashSet()) { it.message.messageId }
    val outside = messages.filter { shown -> shown.message.reply?.messageId?.let { it !in held } == true }
    val quoted = outside.mapNotNull { shown ->
        val reply = shown.message.reply ?: return@mapNotNull null
        val preview = reply.preview ?: return@mapNotNull null
        reply.messageId to preview.toChatMessage(reply.messageId, shown.message.timestamp, chatId, extensionId)
    }.toMap()
    val unavailable = outside.mapNotNullTo(HashSet()) { shown -> shown.message.reply?.takeIf { it.preview == null }?.messageId }
    return ReplyQuotes(quoted = quoted, unavailable = unavailable - quoted.keys)
}

private fun NativeProductRoomEdge.toEdge(): ChatPagingState.Edge = when (this) {
    NativeProductRoomEdge.LOADING -> ChatPagingState.Edge.LOADING
    NativeProductRoomEdge.MORE -> ChatPagingState.Edge.MORE
    NativeProductRoomEdge.END -> ChatPagingState.Edge.END
    NativeProductRoomEdge.FAILED -> ChatPagingState.Edge.FAILED
}

private fun NativeProductRoomMessage.toChatMessage(chatId: ChatId, extensionId: ChatExtensionId): ChatMessage {
    val fromUser = message.origin.participantId == USER_PARTICIPANT
    return ChatMessage(
        id = message.messageId,
        chatId = chatId,
        timestamp = message.timestamp.toLong(),
        origin = if (fromUser) ChatMessageOrigin.User else ChatMessageOrigin.Extension(extensionId),
        content = message.body.toChatContent(extensionId, message.request),
        status = if (fromUser) message.status.toAppChatStatus() else if (unread) ChatMessage.Status.NEW else ChatMessage.Status.IS_READ,
        sortOrder = null,
        replyToMessageId = message.reply?.messageId,
    )
}

/** The quoted message as the product gave it. It quotes only; the feed draws no row for it. */
private fun ChatReplyPreview.toChatMessage(
    messageId: ChatMessageId,
    timestamp: ULong,
    chatId: ChatId,
    extensionId: ChatExtensionId,
): ChatMessage {
    val fromUser = origin.participantId == USER_PARTICIPANT
    return ChatMessage(
        id = messageId,
        chatId = chatId,
        timestamp = timestamp.toLong(),
        origin = if (fromUser) ChatMessageOrigin.User else ChatMessageOrigin.Extension(extensionId),
        content = body.toChatContent(extensionId),
        status = if (fromUser) ChatMessage.Status.IS_SENT else ChatMessage.Status.IS_READ,
        sortOrder = null,
    )
}

private const val USER_PARTICIPANT = "user"
