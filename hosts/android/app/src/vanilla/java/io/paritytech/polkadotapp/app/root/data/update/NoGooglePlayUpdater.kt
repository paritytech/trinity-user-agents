package io.paritytech.polkadotapp.app.root.data.update

import android.app.Activity
import io.paritytech.polkadotapp.app.root.domain.update.GooglePlayUpdater
import javax.inject.Inject

class NoGooglePlayUpdater @Inject constructor() : GooglePlayUpdater {
    override val installedThisApp = false

    override suspend fun offerRecommendedUpdate(activity: Activity) = false

    override fun installDownloadedUpdate() = Unit

    override suspend fun showRequiredUpdate(activity: Activity) = false

    override suspend fun offerRequiredUpdate(activity: Activity) = Unit
}
