package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMediaItemModel
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMediaMetaModel
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatResourceModel
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRoomMetadataModel
import uniffi.truapi.ChatMediaItem
import uniffi.truapi.ChatMediaMeta
import uniffi.truapi.ChatResource
import uniffi.truapi.ChatRoomMetadata

// Maps the Chat Extension v2 values of the bindings to the chat models of the app. The core
// has bounded and screened every value before the bridge sees it.

fun ChatRoomMetadata.toModel() = ChatRoomMetadataModel(description = description, placeholder = placeholder)

fun ChatResource.toModel(): ChatResourceModel = when (this) {
    is ChatResource.Hop -> ChatResourceModel.Hop(identifier.toDataByteArray(), ticket.toDataByteArray(), node, size.toLong())
}

fun ChatMediaItem.toModel(): ChatMediaItemModel = when (this) {
    is ChatMediaItem.Image -> ChatMediaItemModel.Image(resource.toModel(), meta.toModel())
    is ChatMediaItem.Video -> ChatMediaItemModel.Video(resource.toModel(), meta.toModel())
    is ChatMediaItem.File -> ChatMediaItemModel.File(resource.toModel(), meta.toModel(), fileName)
}

private fun ChatMediaMeta.toModel() = ChatMediaMetaModel(
    mimeType = mimeType,
    sizeBytes = sizeBytes?.toLong(),
    width = width?.toInt(),
    height = height?.toInt(),
    placeholder = placeholder,
    alt = alt,
    durationMs = durationMs?.toLong(),
)
