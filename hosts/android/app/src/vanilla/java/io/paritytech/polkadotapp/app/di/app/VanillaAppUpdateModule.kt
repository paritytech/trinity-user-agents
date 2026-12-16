package io.paritytech.polkadotapp.app.di.app

import dagger.Binds
import dagger.Module
import dagger.hilt.InstallIn
import dagger.hilt.components.SingletonComponent
import io.paritytech.polkadotapp.app.root.data.update.NoGooglePlayUpdater
import io.paritytech.polkadotapp.app.root.domain.update.GooglePlayUpdater

@Module
@InstallIn(SingletonComponent::class)
internal interface VanillaAppUpdateModule {
    @Binds
    fun bindGooglePlayUpdater(impl: NoGooglePlayUpdater): GooglePlayUpdater
}
