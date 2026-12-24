package io.paritytech.polkadotapp.feature_chats_impl.data.mappers

import io.paritytech.polkadotapp.common.domain.model.intoAccountId
import io.paritytech.polkadotapp.database.dao.ChatSeenDao
import io.paritytech.polkadotapp.database.model.ChatSeenStateLocal
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatSeenState
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.LastSeenMessage

fun ChatSeenStateLocal.toDomain(): ChatSeenState {
    return ChatSeenState(
        contactAccountId = contactAccountId.intoAccountId(),
        peerSeenOrder = peerSeenOrder,
        lastSentSeen = lastSentSeenMessageId?.let { LastSeenMessage(it, lastSentSeenOrder, lastSentSeenTimestamp) },
    )
}

fun ChatSeenDao.LastSeenMessageProjection.toDomain() = LastSeenMessage(id, sortOrder, timestamp)
