package io.paritytech.polkadotapp.feature_chats_impl.domain.roomPolicy

import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRoomDeclarations
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRoomMetadataModel
import uniffi.truapi.ChatRoomConfig
import uniffi.truapi.ChatRoomPreview
import uniffi.truapi.encodeChatRoomPreview

/**
 * The stored bytes of a configuration, written out as the core pins them: one byte for `productSource`, then one for
 * `reactionDetails`. `ChatRoomDeclarationsScaleConformanceTest` checks that the core reads them back.
 */
fun configBytes(config: ChatRoomConfig): ByteArray = byteArrayOf(config.productSource.toByte(), config.reactionDetails.toByte())

private fun Boolean.toByte(): Byte = if (this) 1 else 0

fun declarations(
    config: ChatRoomConfig? = ChatRoomConfig(productSource = false, reactionDetails = false),
    description: String? = null,
    preview: ChatRoomPreview? = null,
    placeholder: String? = null,
) = ChatRoomDeclarations(
    storedConfig = config?.let { configBytes(it).toDataByteArray() },
    configGeneration = 1,
    metadata = ChatRoomMetadataModel(description = description, placeholder = placeholder),
    storedPreview = preview?.let { encodeChatRoomPreview(it).toDataByteArray() },
)
