package io.paritytech.polkadotapp.feature_app_update_impl.domain

import android.content.Context
import dagger.hilt.android.qualifiers.ApplicationContext
import io.paritytech.polkadotapp.common.utils.Urls
import io.paritytech.polkadotapp.feature_app_update_api.domain.AppUpdatePromptService
import io.paritytech.polkadotapp.feature_app_update_api.domain.GooglePlayUpdater
import io.paritytech.polkadotapp.feature_app_update_api.domain.model.AppUpdateMethod
import io.paritytech.polkadotapp.feature_app_update_api.domain.model.AppUpdatePrompt
import io.paritytech.polkadotapp.tools_remoteconfig_api.RemoteConfigService
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.combine
import javax.inject.Inject
import javax.inject.Singleton

@Singleton
class RealAppUpdatePromptService @Inject constructor(
    @ApplicationContext context: Context,
    private val remoteConfigService: RemoteConfigService,
    private val googlePlayUpdater: GooglePlayUpdater,
) : AppUpdatePromptService {
    private val installedBuild = context.packageManager.getPackageInfo(context.packageName, 0).longVersionCode

    // Held for the process rather than the screen, so "Later" lasts until the app is next launched.
    private val dismissedLatestBuild = MutableStateFlow<Long?>(null)

    override fun observe(): Flow<AppUpdatePrompt> = combine(
        remoteConfigService.observeString(MINIMUM_BUILD_KEY),
        remoteConfigService.observeString(LATEST_BUILD_KEY),
        remoteConfigService.observeString(UPDATE_URL_KEY),
        dismissedLatestBuild,
    ) { minimumBuild, latestBuild, updateUrl, dismissedBuild ->
        val latest = latestBuild.asBuildNumber()
        val method = if (googlePlayUpdater.installedThisApp) {
            AppUpdateMethod.GooglePlay
        } else {
            AppUpdateMethod.Link(updateUrl.trim().takeIf(Urls::isAbsoluteWebUrl))
        }
        when {
            installedBuild < minimumBuild.asBuildNumber() -> AppUpdatePrompt.Required(method)
            installedBuild < latest && latest != dismissedBuild -> AppUpdatePrompt.Recommended(latest, method)
            else -> AppUpdatePrompt.None
        }
    }

    override fun dismissRecommended(latestBuild: Long) {
        dismissedLatestBuild.value = latestBuild
    }

    private companion object {
        const val MINIMUM_BUILD_KEY = "app_update_minimum_build_android"
        const val LATEST_BUILD_KEY = "app_update_latest_build_android"
        const val UPDATE_URL_KEY = "app_update_url_android"
    }
}

private val WholeNumber = Regex("\\d+")

private fun String.asBuildNumber(): Long = trim().takeIf(WholeNumber::matches)?.toLongOrNull() ?: 0
