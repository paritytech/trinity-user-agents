package io.paritytech.polkadotapp.feature_chats_impl.domain.models

import io.paritytech.polkadotapp.common.domain.model.AccountId
import io.paritytech.polkadotapp.common.domain.model.X25519PublicKey
import io.paritytech.polkadotapp.feature_usernames_api.domain.model.Username

class ChatPeerContactData(
    val accountId: AccountId,
    val username: Username,
    val chatKey: X25519PublicKey,
)
