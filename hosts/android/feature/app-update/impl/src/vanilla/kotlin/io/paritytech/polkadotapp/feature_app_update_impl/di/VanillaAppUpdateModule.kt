package io.paritytech.polkadotapp.feature_app_update_impl.di

import dagger.Binds
import dagger.Module
import dagger.hilt.InstallIn
import dagger.hilt.components.SingletonComponent
import io.paritytech.polkadotapp.feature_app_update_api.domain.GooglePlayUpdater
import io.paritytech.polkadotapp.feature_app_update_impl.data.NoGooglePlayUpdater

@Module
@InstallIn(SingletonComponent::class)
internal interface VanillaAppUpdateModule {
    @Binds
    fun bindGooglePlayUpdater(impl: NoGooglePlayUpdater): GooglePlayUpdater
}
