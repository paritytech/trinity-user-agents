package io.paritytech.polkadotapp.feature_chats_impl.domain.models

import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessage

data class ChatMessagePage(
    val messages: List<ChatMessage>,
    val isReady: Boolean,
) {
    val isEmptyRoom: Boolean get() = isReady && messages.isEmpty()
}
