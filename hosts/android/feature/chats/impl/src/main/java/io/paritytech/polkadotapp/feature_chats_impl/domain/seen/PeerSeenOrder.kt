package io.paritytech.polkadotapp.feature_chats_impl.domain.seen

import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageId
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.ChatSeenRepository

suspend fun ChatSeenRepository.findPeerSeenOrder(chatId: ChatId, messageId: ChatMessageId, timestamp: Long): Long? {
    return getOutgoingOrder(chatId, messageId) ?: getHighestSentOutgoingOrderUpTo(chatId, timestamp)
}
