package io.paritytech.polkadotapp.feature_chats_impl.domain.models.scale

import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMediaItemModel
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMediaMetaModel
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatResourceModel
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ProductMessageBody

fun ProductMessageBody.toLocal(): ProductMessageBodyLocal = when (this) {
    is ProductMessageBody.RichText -> ProductMessageBodyLocal.RichText(text, media.map { it.toLocal() })
}

fun ProductMessageBodyLocal.toDomain(): ProductMessageBody = when (this) {
    is ProductMessageBodyLocal.RichText -> ProductMessageBody.RichText(text, media.map { it.toDomain() })
}

fun ChatResourceModel.toLocal(): ChatResourceLocal = when (this) {
    is ChatResourceModel.Hop -> ChatResourceLocal.Hop(identifier.value, ticket.value, node, size)
}

fun ChatResourceLocal.toDomain(): ChatResourceModel = when (this) {
    is ChatResourceLocal.Hop -> ChatResourceModel.Hop(identifier.toDataByteArray(), ticket.toDataByteArray(), node, size)
}

private fun ChatMediaItemModel.toLocal(): ChatMediaItemLocal = when (this) {
    is ChatMediaItemModel.Image -> ChatMediaItemLocal.Image(resource.toLocal(), meta.toLocal())
    is ChatMediaItemModel.Video -> ChatMediaItemLocal.Video(resource.toLocal(), meta.toLocal())
    is ChatMediaItemModel.File -> ChatMediaItemLocal.File(resource.toLocal(), meta.toLocal(), fileName)
}

private fun ChatMediaItemLocal.toDomain(): ChatMediaItemModel = when (this) {
    is ChatMediaItemLocal.Image -> ChatMediaItemModel.Image(resource.toDomain(), meta.toDomain())
    is ChatMediaItemLocal.Video -> ChatMediaItemModel.Video(resource.toDomain(), meta.toDomain())
    is ChatMediaItemLocal.File -> ChatMediaItemModel.File(resource.toDomain(), meta.toDomain(), fileName)
}

private fun ChatMediaMetaModel.toLocal() = ChatMediaMetaLocal(mimeType, sizeBytes, width, height, placeholder, alt)

private fun ChatMediaMetaLocal.toDomain() = ChatMediaMetaModel(mimeType, sizeBytes, width, height, placeholder, alt)
