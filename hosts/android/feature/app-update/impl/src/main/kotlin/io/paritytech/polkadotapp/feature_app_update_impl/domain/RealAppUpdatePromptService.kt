package io.paritytech.polkadotapp.feature_app_update_impl.domain

import android.content.Context
import dagger.hilt.android.qualifiers.ApplicationContext
import io.paritytech.polkadotapp.common.utils.Urls
import io.paritytech.polkadotapp.feature_app_update_api.domain.AppUpdatePromptService
import io.paritytech.polkadotapp.feature_app_update_api.domain.model.AppUpdatePrompt
import io.paritytech.polkadotapp.tools_remoteconfig_api.RemoteConfigService
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.combine
import uniffi.truapi.CoreRemoteConfig
import javax.inject.Inject
import javax.inject.Singleton

@Singleton
class RealAppUpdatePromptService @Inject constructor(
    @ApplicationContext context: Context,
    private val remoteConfigService: RemoteConfigService,
) : AppUpdatePromptService {
    private val installedBuild = context.packageManager.getPackageInfo(context.packageName, 0).longVersionCode

    // Held for the process rather than the screen, so "Later" lasts until the app is next launched.
    private val dismissedLatestBuild = MutableStateFlow<Long?>(null)
    private val disabled = MutableStateFlow(false)

    override fun observe(): Flow<AppUpdatePrompt> = combine(
        remoteConfigService.observeLong(CoreRemoteConfig.APP_UPDATE_MINIMUM_BUILD_ANDROID),
        remoteConfigService.observeLong(CoreRemoteConfig.APP_UPDATE_LATEST_BUILD_ANDROID),
        remoteConfigService.observeString(CoreRemoteConfig.APP_UPDATE_URL_ANDROID),
        dismissedLatestBuild,
    ) { minimumBuild, latestBuild, updateUrl, dismissedBuild ->
        val webLink = updateUrl.trim().takeIf(Urls::isAbsoluteWebUrl)
        when {
            installedBuild < minimumBuild -> AppUpdatePrompt.Required(webLink)
            installedBuild < latestBuild && latestBuild != dismissedBuild -> AppUpdatePrompt.Recommended(latestBuild, webLink)
            else -> AppUpdatePrompt.None
        }
    }.combine(disabled) { prompt, isDisabled -> if (isDisabled) AppUpdatePrompt.None else prompt }

    override fun dismissRecommended(latestBuild: Long) {
        dismissedLatestBuild.value = latestBuild
    }

    override fun disable() {
        disabled.value = true
    }
}
