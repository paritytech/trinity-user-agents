package io.paritytech.polkadotapp.feature_chats_impl.domain.models

import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.Order
import uniffi.truapi.ChatListOrderKey
import uniffi.truapi.ChatListRow
import uniffi.truapi.chatListOrder as coreChatListOrder

/**
 * The order of the chat list, as the core's chat list rules give it: the pinned rows first, then the others, each part
 * newest first. A product room with a product time sorts by it; any other row by its newest stored message.
 *
 * [summaries] are the rows before their product room rows apply, so the message time of a room is its own. Equal product
 * rooms go by the hex form of the chat id, which keeps the order of the id bytes. Every other chat has the same empty
 * tie-break, and the order is stable, so equal chats keep the order the host gave them.
 */
internal fun chatListOrder(summaries: List<ChatSummary>, rows: Map<ChatId, ChatListRow>): List<ChatSummary> {
    val keys = summaries.map { summary ->
        val row = rows[summary.chatId]
        ChatListOrderKey(
            pinned = summary.order == Order.PinToTop || row?.pinned == true,
            productTime = row?.productTime,
            messageOrder = summary.lastMessageSortOrder,
            messageTime = summary.timestamp.coerceAtLeast(0).toULong(),
            tieBreak = if (row != null) summary.chatId.value.toString() else "",
        )
    }
    return coreChatListOrder(keys).map { summaries[it.toInt()] }
}
