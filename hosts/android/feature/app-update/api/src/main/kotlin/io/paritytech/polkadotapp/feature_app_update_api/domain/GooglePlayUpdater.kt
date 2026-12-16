package io.paritytech.polkadotapp.feature_app_update_api.domain

import android.app.Activity

/** Google Play's in-app updates. Google Play can only update an install it made. */
interface GooglePlayUpdater {
    val installedThisApp: Boolean

    /**
     * For each time the app comes to the front with an update the user may skip. Shows Google Play's dialog once per
     * launch, which downloads the update while the app stays in use. True once that update has downloaded and waits for
     * [installDownloadedUpdate].
     */
    suspend fun offerRecommendedUpdate(activity: Activity): Boolean

    /** Restarts the app into the update Google Play has downloaded. */
    fun installDownloadedUpdate()

    /** Shows the screen for an update the app cannot run without. False when Google Play has no update to offer. */
    suspend fun showRequiredUpdate(activity: Activity): Boolean

    /**
     * For each time the screen blocking an outdated build comes to the front. Shows the required update the first time,
     * and afterwards only to continue one the user accepted, so a user who dismissed it can read why they are blocked.
     */
    suspend fun offerRequiredUpdate(activity: Activity)
}
