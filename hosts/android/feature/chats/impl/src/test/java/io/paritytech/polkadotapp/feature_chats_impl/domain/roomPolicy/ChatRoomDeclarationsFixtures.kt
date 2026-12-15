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

/**
 * The stored bytes of a configuration in the Android layout, written out as the core pins them: `productSource`,
 * `reactionDetails`, then five fields written empty. A change of that layout fails here and in the core.
 */
fun androidConfigBytes(config: ChatRoomConfig): ByteArray =
    byteArrayOf(config.productSource.toByte(), config.reactionDetails.toByte(), 0, 0, 0, 0, 0)

private fun Boolean.toByte(): Byte = if (this) 1 else 0

fun declarations(
    config: ChatRoomConfig? = ChatRoomConfig(productSource = false, reactionDetails = false),
    description: String? = null,
    preview: ChatRoomPreview? = null,
    placeholder: String? = null,
) = ChatRoomDeclarations(
    storedConfig = config?.let { androidConfigBytes(it).toDataByteArray() },
    configGeneration = 1,
    metadata = ChatRoomMetadataModel(description = description, placeholder = placeholder),
    storedPreview = preview?.let { encodeChatRoomPreview(it, ProductRoomRules.layout).toDataByteArray() },
    legacyPreview = null,
)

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
