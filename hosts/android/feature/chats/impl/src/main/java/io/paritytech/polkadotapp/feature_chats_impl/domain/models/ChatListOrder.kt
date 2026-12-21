package io.paritytech.polkadotapp.feature_chats_impl.domain.models

import io.paritytech.polkadotapp.feature_chats_api.domain.model.Order
import uniffi.truapi.ChatListOrderKey
import uniffi.truapi.chatListOrder as coreChatListOrder

/**
 * Orders the chat list with the core's rules: pinned rows first, then the others, each part newest
 * first. Native chats keep the order of their stored messages and, for equal rows, the order the
 * host gave them. A product room served by the Rust store uses its declared time or its newest
 * stored message time, so unrelated store counters are never compared.
 */
internal fun chatListOrder(summaries: List<ChatSummary>): List<ChatSummary> {
    val keys = summaries.map { summary ->
        ChatListOrderKey(
            pinned = summary.order == Order.PinToTop,
            productTime = summary.productTime?.coerceAtLeast(0)?.toULong(),
            messageOrder = summary.lastMessageSortOrder,
            messageTime = summary.timestamp.coerceAtLeast(0).toULong(),
            tieBreak = if (summary.fromProductStore) summary.chatId.value.toString() else "",
        )
    }
    return coreChatListOrder(keys).map { summaries[it.toInt()] }
}
