package io.paritytech.polkadotapp.feature_app_update_impl.data

import android.app.Activity
import android.content.Context
import com.google.android.play.core.appupdate.AppUpdateInfo
import com.google.android.play.core.appupdate.AppUpdateManager
import com.google.android.play.core.appupdate.AppUpdateOptions
import com.google.android.play.core.install.model.AppUpdateType
import com.google.android.play.core.install.model.InstallStatus
import com.google.android.play.core.install.model.UpdateAvailability
import dagger.hilt.android.qualifiers.ApplicationContext
import io.paritytech.polkadotapp.feature_app_update_api.domain.GooglePlayUpdater
import io.paritytech.polkadotapp.tools_common.executeSuspend
import timber.log.Timber
import javax.inject.Inject
import javax.inject.Singleton

@Singleton
class RealGooglePlayUpdater @Inject constructor(
    @ApplicationContext context: Context,
    private val appUpdateManager: AppUpdateManager,
) : GooglePlayUpdater {
    private var recommendedUpdateOffered = false
    private var requiredUpdateOffered = false

    // `getInstallSourceInfo` replaces this call from API 30, above the app's minimum, and names the same installer.
    @Suppress("DEPRECATION")
    override val installedThisApp by lazy {
        context.packageManager.getInstallerPackageName(context.packageName) == GOOGLE_PLAY_STORE
    }

    override suspend fun offerRecommendedUpdate(activity: Activity): Boolean {
        val update = pendingUpdate() ?: return false
        if (update.installStatus() == InstallStatus.DOWNLOADED) return true
        if (!recommendedUpdateOffered && !update.isInProgress) {
            recommendedUpdateOffered = start(update, activity, AppUpdateType.FLEXIBLE)
        }
        return false
    }

    override fun installDownloadedUpdate() {
        appUpdateManager.completeUpdate()
            .addOnFailureListener { Timber.w(it, "Google Play could not install the downloaded update") }
    }

    override suspend fun showRequiredUpdate(activity: Activity): Boolean {
        val update = pendingUpdate() ?: return false
        return start(update, activity, AppUpdateType.IMMEDIATE)
    }

    override suspend fun offerRequiredUpdate(activity: Activity) {
        val update = pendingUpdate() ?: return
        if (requiredUpdateOffered && !update.isInProgress) return
        requiredUpdateOffered = start(update, activity, AppUpdateType.IMMEDIATE)
    }

    private suspend fun pendingUpdate(): AppUpdateInfo? = appUpdateManager.appUpdateInfo.executeSuspend()
        .onFailure { Timber.w(it, "Google Play could not be asked for an update") }
        .getOrNull()

    private fun start(update: AppUpdateInfo, activity: Activity, type: Int): Boolean {
        val canStart = update.isInProgress ||
            update.updateAvailability() == UpdateAvailability.UPDATE_AVAILABLE && update.isUpdateTypeAllowed(type)
        if (canStart) {
            appUpdateManager.startUpdateFlow(update, activity, AppUpdateOptions.defaultOptions(type))
                .addOnFailureListener { Timber.w(it, "Google Play could not show the update") }
        }
        return canStart
    }
}

private const val GOOGLE_PLAY_STORE = "com.android.vending"

private val AppUpdateInfo.isInProgress
    get() = updateAvailability() == UpdateAvailability.DEVELOPER_TRIGGERED_UPDATE_IN_PROGRESS
