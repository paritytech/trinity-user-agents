package io.paritytech.polkadotapp.feature_app_update_impl.di

import android.content.Context
import com.google.android.play.core.appupdate.AppUpdateManager
import com.google.android.play.core.appupdate.AppUpdateManagerFactory
import dagger.Binds
import dagger.Module
import dagger.Provides
import dagger.hilt.InstallIn
import dagger.hilt.android.qualifiers.ApplicationContext
import dagger.hilt.components.SingletonComponent
import io.paritytech.polkadotapp.feature_app_update_api.domain.GooglePlayUpdater
import io.paritytech.polkadotapp.feature_app_update_impl.data.RealGooglePlayUpdater

@Module
@InstallIn(SingletonComponent::class)
internal interface GPAppUpdateModule {
    companion object {
        @Provides
        fun provideAppUpdateManager(@ApplicationContext context: Context): AppUpdateManager =
            AppUpdateManagerFactory.create(context)
    }

    @Binds
    fun bindGooglePlayUpdater(impl: RealGooglePlayUpdater): GooglePlayUpdater
}
