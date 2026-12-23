package io.paritytech.polkadotapp.feature_balances_api.data.type

import io.paritytech.polkadotapp.chains.multiNetwork.chain.model.Chain
import io.paritytech.polkadotapp.chains.multiNetwork.requests.SharedRequestsBuilder
import io.paritytech.polkadotapp.common.domain.model.AccountId
import io.paritytech.polkadotapp.feature_balances_api.domain.model.AccountBalanceUpdate
import io.paritytech.polkadotapp.feature_balances_api.domain.model.TokenBalance
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.map

/**
 * Balance type that can be used when asset is directly known to the app: there exists a
 * [Chain.Asset] in config
 */
interface TokenBalanceType {
    suspend fun subscribeAccountBalanceUpdates(
        accountId: AccountId,
        subscriptionBuilder: SharedRequestsBuilder? = null
    ): Flow<AccountBalanceUpdate>

    suspend fun getBalance(accountId: AccountId): TokenBalance
}

suspend fun TokenBalanceType.subscribeAccountBalance(
    accountId: AccountId,
    subscriptionBuilder: SharedRequestsBuilder? = null
): Flow<TokenBalance> {
    return subscribeAccountBalanceUpdates(accountId, subscriptionBuilder).map { it.balance }
}
