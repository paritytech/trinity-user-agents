package io.paritytech.polkadotapp.feature_balances_impl.data.type.nativeType

import dagger.assisted.Assisted
import dagger.assisted.AssistedFactory
import dagger.assisted.AssistedInject
import io.paritytech.polkadotapp.chains.di.RemoteSourceQualifier
import io.paritytech.polkadotapp.chains.multiNetwork.ChainRegistry
import io.paritytech.polkadotapp.chains.multiNetwork.chain.model.Chain
import io.paritytech.polkadotapp.chains.multiNetwork.requests.SharedRequestsBuilder
import io.paritytech.polkadotapp.chains.network.binding.AccountInfo
import io.paritytech.polkadotapp.chains.network.binding.orEmpty
import io.paritytech.polkadotapp.chains.storage.source.StorageDataSource
import io.paritytech.polkadotapp.chains.storage.source.query.metadata
import io.paritytech.polkadotapp.chains.storage.source.subscribeWithOptionalSharing
import io.paritytech.polkadotapp.chains.storage.typed.account
import io.paritytech.polkadotapp.chains.storage.typed.system
import io.paritytech.polkadotapp.common.domain.model.AccountId
import io.paritytech.polkadotapp.feature_balances_api.data.type.TokenBalanceType
import io.paritytech.polkadotapp.feature_balances_api.domain.model.AccountBalanceUpdate
import io.paritytech.polkadotapp.feature_balances_api.domain.model.TokenBalance
import io.paritytech.polkadotapp.feature_balances_impl.domain.model.RealTokenBalance
import io.paritytech.polkadotapp.feature_balances_impl.domain.model.TransferableMode
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.map
import javax.inject.Singleton

internal class NativeTokenBalanceType @AssistedInject constructor(
    @RemoteSourceQualifier private val remoteStorageDataSource: StorageDataSource,
    private val chainRegistry: ChainRegistry,
    @Assisted private val asset: Chain.Asset,
) : TokenBalanceType {
    @AssistedFactory
    @Singleton
    interface Factory {
        fun create(asset: Chain.Asset): NativeTokenBalanceType
    }

    override suspend fun subscribeAccountBalanceUpdates(
        accountId: AccountId,
        subscriptionBuilder: SharedRequestsBuilder?
    ): Flow<AccountBalanceUpdate> {
        val chain = chainRegistry.getChain(asset.chainId)
        return remoteStorageDataSource.subscribeWithOptionalSharing(chain.id, subscriptionBuilder) {
            metadata.system.account.observeWithRaw(accountId).map {
                val balance = it.value.orEmpty().toTokenBalance()
                AccountBalanceUpdate(it.at!!, balance)
            }
        }
    }

    override suspend fun getBalance(accountId: AccountId): TokenBalance {
        return remoteStorageDataSource.query(asset.chainId) {
            metadata.system.account.query(accountId).orEmpty().toTokenBalance()
        }
    }

    private fun AccountInfo.toTokenBalance(): TokenBalance {
        val transferableMode = if (data.flags.holdsAndFreezesEnabled()) {
            TransferableMode.HOLDS_AND_FREEZES
        } else {
            TransferableMode.LEGACY
        }

        return RealTokenBalance(
            token = asset,
            free = data.free,
            reserved = data.reserved,
            frozen = data.frozen,
            transferableMode = transferableMode
        )
    }
}
