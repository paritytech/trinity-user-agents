package io.paritytech.polkadotapp.tools_backup_impl.di

import dagger.Binds
import dagger.Module
import dagger.hilt.InstallIn
import dagger.hilt.components.SingletonComponent
import io.paritytech.polkadotapp.tools_backup_api.domain.WalletPasskeysService
import io.paritytech.polkadotapp.tools_backup_impl.domain.RealWalletPasskeysService

@Module
@InstallIn(SingletonComponent::class)
internal interface BackupModule {
    @Binds
    fun bindWalletPasskeysService(impl: RealWalletPasskeysService): WalletPasskeysService
}
