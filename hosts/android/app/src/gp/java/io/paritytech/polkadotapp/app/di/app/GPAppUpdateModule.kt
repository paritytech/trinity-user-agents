package io.paritytech.polkadotapp.app.di.app

import android.content.Context
import com.google.android.play.core.appupdate.AppUpdateManager
import com.google.android.play.core.appupdate.AppUpdateManagerFactory
import dagger.Binds
import dagger.Module
import dagger.Provides
import dagger.hilt.InstallIn
import dagger.hilt.android.qualifiers.ApplicationContext
import dagger.hilt.components.SingletonComponent
import io.paritytech.polkadotapp.app.root.data.update.RealGooglePlayUpdater
import io.paritytech.polkadotapp.app.root.domain.update.GooglePlayUpdater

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
