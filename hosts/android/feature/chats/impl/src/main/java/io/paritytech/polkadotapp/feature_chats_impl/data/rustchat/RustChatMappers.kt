package io.paritytech.polkadotapp.feature_chats_impl.data.rustchat

import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatExtensionId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessage
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageOrigin
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ProductsMessageContent
import uniffi.truapi.ChatMessageAuthor
import uniffi.truapi.ChatMessageBody
import uniffi.truapi.ChatMessageStatus
import uniffi.truapi.ChatPreviewMessage
import uniffi.truapi.NativeChatMessage

internal fun ChatMessageBody.toChatContent(
    extensionId: ChatExtensionId,
    request: Boolean = false,
): ChatMessage.Content {
    val content = when (this) {
        is ChatMessageBody.Text -> ChatMessage.Content.Text(text)
        is ChatMessageBody.RichText -> if (media.isEmpty()) {
            ChatMessage.Content.Text(text.orEmpty())
        } else {
            ChatMessage.Content.Unsupported(ByteArray(0))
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

private const val USER_PARTICIPANT = "user"
