package io.paritytech.polkadotapp.feature_balances_impl.di

import dagger.Binds
import dagger.Module
import dagger.hilt.InstallIn
import dagger.hilt.components.SingletonComponent
import io.paritytech.polkadotapp.feature_balances_api.data.type.TokenBalanceTypeRegistry
import io.paritytech.polkadotapp.feature_balances_impl.data.type.RealTokenBalanceTypeRegistry

@Module
@InstallIn(SingletonComponent::class)
internal interface BalancesFeatureApiModule {
    @Binds
    fun bindTokenBalanceTypeRegistry(impl: RealTokenBalanceTypeRegistry): TokenBalanceTypeRegistry
}
