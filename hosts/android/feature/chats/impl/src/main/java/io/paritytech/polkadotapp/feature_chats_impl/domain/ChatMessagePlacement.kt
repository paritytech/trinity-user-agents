package io.paritytech.polkadotapp.feature_chats_impl.domain

import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.SyncedMessagePlacement

sealed interface ChatMessagePlacement {
    data object Latest : ChatMessagePlacement

    data object ByTimestamp : ChatMessagePlacement

    data class SameAs(val messageId: ChatMessageId) : ChatMessagePlacement

    data class AtSortOrder(val sortOrder: Long) : ChatMessagePlacement
}

internal fun SyncedMessagePlacement.toChatMessagePlacement(senderOrder: Long): ChatMessagePlacement = when (this) {
    SyncedMessagePlacement.BY_TIMESTAMP -> ChatMessagePlacement.ByTimestamp
    SyncedMessagePlacement.SENDER_ORDER -> ChatMessagePlacement.AtSortOrder(senderOrder)
}
