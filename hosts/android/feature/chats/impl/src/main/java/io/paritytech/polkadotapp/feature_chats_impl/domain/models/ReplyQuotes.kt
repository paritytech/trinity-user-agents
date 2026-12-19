package io.paritytech.polkadotapp.feature_chats_impl.domain.models

import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessage
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageId

/**
 * What the replies of a room that pages quote outside the messages it shows: the product's quote of each such message,
 * and the messages the product gave no quote for because it no longer has them. A room that shows all its messages
 * has [NONE].
 */
data class ReplyQuotes(
    val quoted: Map<ChatMessageId, ChatMessage> = emptyMap(),
    val unavailable: Set<ChatMessageId> = emptySet(),
) {
    companion object {
        val NONE = ReplyQuotes()
    }
}
