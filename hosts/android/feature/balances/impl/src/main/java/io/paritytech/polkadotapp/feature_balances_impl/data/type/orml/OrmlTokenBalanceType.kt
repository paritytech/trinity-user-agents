package io.paritytech.polkadotapp.feature_balances_impl.data.type.orml

import dagger.assisted.Assisted
import dagger.assisted.AssistedFactory
import dagger.assisted.AssistedInject
import io.paritytech.polkadotapp.chains.di.RemoteSourceQualifier
import io.paritytech.polkadotapp.chains.multiNetwork.chain.model.Chain
import io.paritytech.polkadotapp.chains.multiNetwork.chain.model.currencyId
import io.paritytech.polkadotapp.chains.multiNetwork.requests.SharedRequestsBuilder
import io.paritytech.polkadotapp.chains.storage.source.StorageDataSource
import io.paritytech.polkadotapp.chains.storage.source.query.metadata
import io.paritytech.polkadotapp.chains.storage.source.subscribeWithOptionalSharing
import io.paritytech.polkadotapp.chains.util.requireOrml
import io.paritytech.polkadotapp.common.domain.model.AccountId
import io.paritytech.polkadotapp.feature_balances_api.data.type.TokenBalanceType
import io.paritytech.polkadotapp.feature_balances_api.domain.model.AccountBalanceUpdate
import io.paritytech.polkadotapp.feature_balances_api.domain.model.TokenBalance
import io.paritytech.polkadotapp.feature_balances_impl.data.type.orml.api.accounts
import io.paritytech.polkadotapp.feature_balances_impl.data.type.orml.api.tokens
import io.paritytech.polkadotapp.feature_balances_impl.data.type.orml.model.orEmpty
import io.paritytech.polkadotapp.feature_balances_impl.data.type.orml.model.toTokenBalance
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.map
import javax.inject.Singleton

internal class OrmlTokenBalanceType @AssistedInject constructor(
    @RemoteSourceQualifier private val remoteStorageSource: StorageDataSource,
    @Assisted private val asset: Chain.Asset,
) : TokenBalanceType {
    private val ormlType = asset.requireOrml()

    @AssistedFactory
    @Singleton
    interface Factory {
        fun create(asset: Chain.Asset): OrmlTokenBalanceType
    }

    override suspend fun subscribeAccountBalanceUpdates(
        accountId: AccountId,
        subscriptionBuilder: SharedRequestsBuilder?
    ): Flow<AccountBalanceUpdate> {
        return remoteStorageSource.subscribeWithOptionalSharing(asset.chainId, subscriptionBuilder) {
            val currencyId = ormlType.currencyId(runtime)

            metadata.tokens.accounts.observeWithRaw(accountId, currencyId)
                .map {
                    val balance = it.value.orEmpty().toTokenBalance(asset)
                    AccountBalanceUpdate(it.at!!, balance)
                }
        }
    }

    override suspend fun getBalance(accountId: AccountId): TokenBalance {
        return remoteStorageSource.query(asset.chainId) {
            val currencyId = ormlType.currencyId(runtime)
            metadata.tokens.accounts.query(accountId, currencyId).orEmpty().toTokenBalance(asset)
        }
    }
}
