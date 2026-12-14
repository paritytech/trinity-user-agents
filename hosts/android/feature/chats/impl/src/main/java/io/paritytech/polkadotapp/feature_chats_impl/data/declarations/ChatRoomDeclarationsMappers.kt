package io.paritytech.polkadotapp.feature_chats_impl.data.declarations

import io.novasama.substrate_sdk_android.koltinx_serialization_scale.binary.BinaryScale
import io.novasama.substrate_sdk_android.koltinx_serialization_scale.binary.decodeFromByteArray
import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.database.model.ChatRoomDeclarationsLocal
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatPreviewReactionModel
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRoomActivityModel
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRoomBadgeModel
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRoomDeclarations
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRoomMetadataModel
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRoomPreviewModel
import io.paritytech.polkadotapp.feature_chats_api.domain.productRoom.ProductMessageStatusModel
import io.paritytech.polkadotapp.feature_chats_api.domain.productRoom.ProductRoomMessage
import io.paritytech.polkadotapp.feature_chats_api.domain.productRoom.ProductRoomRules
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.CustomContentDecoder
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.scale.toDomain
import kotlinx.serialization.encodeToByteArray
import timber.log.Timber
import uniffi.truapi.decodeChatRoomPreview

// The core's chat room rules encode and read the configuration and the preview. A preview that the core cannot read
// can hold the message content of the app, as an earlier build stored it. It still shows: the core reads the same
// preview without its messages, and the row takes the messages from the stored content.
fun ChatRoomDeclarationsLocal.toDomain(decoder: CustomContentDecoder): ChatRoomDeclarations {
    val legacyPreview = preview?.takeIf { decodeChatRoomPreview(it, ProductRoomRules.layout) == null }?.decodeLegacyPreviewOrNull()
    return ChatRoomDeclarations(
        storedConfig = config?.toDataByteArray(),
        configGeneration = configGeneration,
        metadata = ChatRoomMetadataModel(description = description, placeholder = placeholder),
        storedPreview = (legacyPreview?.withoutMessages()?.encode() ?: preview)?.toDataByteArray(),
        legacyPreview = legacyPreview?.toDomain(decoder),
    )
}

// A preview in its first layout reads as not pinned and without an activity. A value that does not decode reads as
// "not declared", so the host default applies until the product declares again.
private fun ByteArray.decodeLegacyPreviewOrNull(): ChatRoomPreviewLocal? =
    runCatching { BinaryScale.decodeFromByteArray<ChatRoomPreviewLocal>(this) }
        .recoverCatching { BinaryScale.decodeFromByteArray<ChatRoomPreviewFirstLayoutLocal>(this).toCurrentLayout() }
        .onFailure { Timber.w(it, "Cannot decode the preview of a chat room") }
        .getOrNull()

private fun ChatRoomPreviewFirstLayoutLocal.toCurrentLayout() = ChatRoomPreviewLocal(
    timestamp = timestamp,
    badge = badge,
    lastMessage = lastMessage,
    lastReaction = lastReaction,
    unseenReactions = unseenReactions,
    pinned = false,
    activity = null,
)

// Without its messages, the stored layout is the layout of the core.
private fun ChatRoomPreviewLocal.withoutMessages() = ChatRoomPreviewLocal(
    timestamp = timestamp,
    badge = badge,
    lastMessage = null,
    lastReaction = lastReaction?.let { PreviewReactionLocal(it.emoji, it.byUser, message = null, it.removed) },
    unseenReactions = unseenReactions,
    pinned = pinned,
    activity = activity,
)

private fun ChatRoomPreviewLocal.encode(): ByteArray = BinaryScale.encodeToByteArray(this)

private fun ChatRoomPreviewLocal.toDomain(decoder: CustomContentDecoder) = ChatRoomPreviewModel(
    timestamp = timestamp,
    badge = badge?.let {
        when (it) {
            ChatRoomBadgeLocal.Hidden -> ChatRoomBadgeModel.Count(0)
            is ChatRoomBadgeLocal.UnreadCount -> ChatRoomBadgeModel.Count(it.count)
            is ChatRoomBadgeLocal.Image -> ChatRoomBadgeModel.Image(it.icon)
        }
    },
    lastMessage = lastMessage?.toDomain(decoder),
    lastReaction = lastReaction?.let { ChatPreviewReactionModel(it.emoji, it.byUser, it.message?.toDomain(decoder), it.removed) },
    unseenReactions = unseenReactions,
    pinned = pinned,
    activity = activity?.let { ChatRoomActivityModel(it.text, it.ongoing) },
)

private fun PreviewMessageLocal.toDomain(decoder: CustomContentDecoder) = ProductRoomMessage(
    messageId = messageId,
    participantId = participantId,
    timestamp = timestamp,
    content = content.toDomain(decoder),
    status = when (status) {
        PreviewMessageStatusLocal.PREPARING -> ProductMessageStatusModel.PREPARING
        PreviewMessageStatusLocal.SENT -> ProductMessageStatusModel.SENT
        PreviewMessageStatusLocal.DELIVERED -> ProductMessageStatusModel.DELIVERED
        PreviewMessageStatusLocal.READ -> ProductMessageStatusModel.READ
        PreviewMessageStatusLocal.FAILED -> ProductMessageStatusModel.FAILED
    },
    replyTo = replyTo,
    editedAt = editedAt,
    reactions = emptyList(),
    request = request,
)
