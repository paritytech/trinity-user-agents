package io.paritytech.polkadotapp.feature_chats_impl.domain.roomPolicy

import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatPreviewReactionModel
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRoomActivityModel
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRoomBadgeModel
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRoomDeclarations
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRoomMetadataModel
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRoomPreviewModel
import io.paritytech.polkadotapp.feature_chats_api.domain.productRoom.ProductRoomMessage
import io.paritytech.polkadotapp.feature_chats_api.domain.productRoom.ProductRoomRules
import uniffi.truapi.ChatRoomConfig
import uniffi.truapi.ChatRoomPreview
import uniffi.truapi.encodeChatRoomPreview

fun declarations(
    config: ChatRoomConfig? = ChatRoomConfig(productSource = false, reactionDetails = false),
    description: String? = null,
    preview: ChatRoomPreview? = null,
    placeholder: String? = null,
) = ChatRoomDeclarations(
    storedConfig = config?.let { storedConfigBytes(it).toDataByteArray() },
    configGeneration = 1,
    metadata = ChatRoomMetadataModel(description = description, placeholder = placeholder),
    storedPreview = preview?.let { encodeChatRoomPreview(it, ProductRoomRules.layout).toDataByteArray() },
    legacyPreview = null,
)

/**
 * The bytes that the Android store keeps for [config], frozen from the core's fixtures: the two flags, then the five
 * fields of the first layout written empty. The core writes them through `chatRoomConfigDecision`.
 */
fun storedConfigBytes(config: ChatRoomConfig): ByteArray =
    byteArrayOf(config.productSource.toByte(), config.reactionDetails.toByte(), 0, 0, 0, 0, 0)

private fun Boolean.toByte(): Byte = if (this) 1 else 0

fun preview(
    timestamp: Long? = null,
    badge: ChatRoomBadgeModel? = null,
    lastMessage: ProductRoomMessage? = null,
    lastReaction: ChatPreviewReactionModel? = null,
    unseenReactions: Int = 0,
    pinned: Boolean = false,
    activity: ChatRoomActivityModel? = null,
) = ChatRoomPreviewModel(
    timestamp = timestamp,
    badge = badge,
    lastMessage = lastMessage,
    lastReaction = lastReaction,
    unseenReactions = unseenReactions,
    pinned = pinned,
    activity = activity,
)
