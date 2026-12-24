package io.paritytech.polkadotapp.feature_settings_impl.di

import dagger.Binds
import dagger.Module
import dagger.hilt.InstallIn
import dagger.hilt.components.SingletonComponent
import dagger.multibindings.IntoSet
import io.paritytech.polkadotapp.common.presentation.tabs.TabWarningProvider
import io.paritytech.polkadotapp.feature_settings_api.data.storage.DockletAutoHideStorage
import io.paritytech.polkadotapp.feature_settings_impl.data.storage.RealDockletAutoHideStorage
import io.paritytech.polkadotapp.feature_settings_impl.domain.RestoredBalanceTabWarningProvider

@Module
@InstallIn(SingletonComponent::class)
internal interface SettingsDataModule {
    @Binds
    fun bindDockletAutoHideStorage(impl: RealDockletAutoHideStorage): DockletAutoHideStorage

    @Binds
    @IntoSet
    fun bindRestoredBalanceTabWarningProvider(impl: RestoredBalanceTabWarningProvider): TabWarningProvider
}
