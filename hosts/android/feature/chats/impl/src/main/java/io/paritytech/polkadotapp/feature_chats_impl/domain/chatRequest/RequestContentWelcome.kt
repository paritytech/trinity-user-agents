package io.paritytech.polkadotapp.feature_chats_impl.domain.chatRequest

import io.novasama.substrate_sdk_android.koltinx_serialization_scale.binary.BinaryScale
import io.paritytech.polkadotapp.common.utils.decodeFromByteArrayCatching
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessage
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRequestId
import io.paritytech.polkadotapp.feature_chats_transport_protocol.scale.VersionedRequestContent
import timber.log.Timber

fun decodeRequestWelcome(requestId: ChatRequestId, encodedContent: ByteArray): ChatMessage.Content.RichText? {
    val content = BinaryScale.decodeFromByteArrayCatching<VersionedRequestContent>(encodedContent)
        .onFailure { Timber.w(it, "Failed to decode the content of synced request $requestId") }
        .getOrNull()
    val welcome = when (content) {
        is VersionedRequestContent.V1 -> content.content.welcomeMessage
        is VersionedRequestContent.V2 -> content.content.welcomeMessage
        is VersionedRequestContent.Cancel, null -> null
    } ?: return null

    return ChatMessage.Content.RichText(text = welcome.text, attachments = emptyList())
}
