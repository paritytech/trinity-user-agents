package io.paritytech.polkadotapp.feature_chats_api.domain

import io.paritytech.polkadotapp.common.domain.model.AccountId
import kotlinx.coroutines.flow.Flow

interface PeerLeftChatRepository {
    fun subscribeIsPeerLeft(contactAccountId: AccountId): Flow<Boolean>
}
