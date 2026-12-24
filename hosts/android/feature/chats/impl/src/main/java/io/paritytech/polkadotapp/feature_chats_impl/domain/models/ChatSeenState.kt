package io.paritytech.polkadotapp.feature_chats_impl.domain.models

import io.paritytech.polkadotapp.common.domain.model.AccountId

class ChatSeenState(
    val contactAccountId: AccountId,
    val peerSeenOrder: Long,
    val lastSentSeen: LastSeenMessage?,
)
