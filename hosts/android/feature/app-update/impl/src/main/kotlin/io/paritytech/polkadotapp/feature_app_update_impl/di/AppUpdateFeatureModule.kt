package io.paritytech.polkadotapp.feature_app_update_impl.di

import dagger.Binds
import dagger.Module
import dagger.hilt.InstallIn
import dagger.hilt.components.SingletonComponent
import io.paritytech.polkadotapp.feature_app_update_api.domain.AppUpdatePromptService
import io.paritytech.polkadotapp.feature_app_update_impl.domain.RealAppUpdatePromptService
import javax.inject.Singleton

@Module
@InstallIn(SingletonComponent::class)
interface AppUpdateFeatureModule {
    @Binds
    @Singleton
    fun bindAppUpdatePromptService(impl: RealAppUpdatePromptService): AppUpdatePromptService
}
