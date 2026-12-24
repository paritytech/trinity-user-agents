package io.paritytech.polkadotapp.feature_chats_impl.domain.extension

import io.paritytech.polkadotapp.common.domain.model.AccountId
import io.paritytech.polkadotapp.common.domain.model.intoAccountId
import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.common.utils.filterNotNull
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessage.Content.CoinagePayment
import io.paritytech.polkadotapp.feature_coinage_api.domain.model.CoinPrivateKey
import io.paritytech.polkadotapp.feature_coinage_api.domain.model.deriveKeypairOrNull

internal fun CoinagePayment.accountIdsByCoinKey(): Map<CoinPrivateKey, AccountId> =
    coinKeys.map { it.toDataByteArray() }
        .associateWith { it.deriveAccountIdOrNull() }
        .filterNotNull()

private fun CoinPrivateKey.deriveAccountIdOrNull(): AccountId? = deriveKeypairOrNull()?.publicKey?.intoAccountId()
