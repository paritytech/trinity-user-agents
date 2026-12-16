package io.paritytech.polkadotapp.feature_app_update_impl.data

import android.app.Activity
import io.paritytech.polkadotapp.feature_app_update_api.domain.GooglePlayUpdater
import javax.inject.Inject

class NoGooglePlayUpdater @Inject constructor() : GooglePlayUpdater {
    override val installedThisApp = false

    override suspend fun offerRecommendedUpdate(activity: Activity) = false

    override fun installDownloadedUpdate() = Unit

    override suspend fun showRequiredUpdate(activity: Activity) = false

    override suspend fun offerRequiredUpdate(activity: Activity) = Unit
}
